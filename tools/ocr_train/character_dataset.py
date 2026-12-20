"""Export operator-verified full-plate crops for character annotation.

This module never creates character boxes. It only copies immutable source crops and
records their verification/passage provenance in a JSONL manifest.
"""
from __future__ import annotations

import json
import shutil
import sqlite3
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Iterable

from PIL import Image

try:
    from .benchmark_utils import is_complete_label
except ImportError:  # script execution from tools/ocr_train
    from benchmark_utils import is_complete_label


@dataclass(frozen=True)
class VerifiedCrop:
    plate_read_id: int
    passage_id: str
    camera_id: int | None
    label: str
    image_variant: str
    source_filename: str
    output_filename: str
    verification: str
    timestamp: str
    ocr_model: str | None


def _verified_label(plate: str | None, corrected: str | None, is_correct: int | bool) -> str | None:
    value = plate if bool(is_correct) else corrected
    if not value:
        return None
    label = value.strip().upper().replace(" ", "")
    return label if is_complete_label(label) else None


def _safe_source_path(snapshot_dir: Path, value: str | None) -> tuple[str, Path] | None:
    if not value:
        return None
    source = Path(value)
    if source.name != value or source.name in {".", ".."}:
        return None
    path = snapshot_dir / source.name
    if not path.is_file():
        return None
    return source.name, path


def _valid_image(path: Path) -> bool:
    try:
        with Image.open(path) as image:
            image.verify()
        return True
    except (OSError, ValueError):
        return False


def _rows(db_path: Path, limit: int | None) -> Iterable[sqlite3.Row]:
    uri = f"file:{db_path.resolve().as_posix()}?mode=ro"
    connection = sqlite3.connect(uri, uri=True)
    connection.row_factory = sqlite3.Row
    try:
        query = """
            SELECT id, passage_id, camera_id, plate, corrected_plate, is_correct,
                   verification_status, plate_crop_original, plate_crop, timestamp,
                   ocr_model
            FROM plate_reads
            WHERE is_correct IS NOT NULL
              AND (verification_status IN ('VERIFIED', 'CORRECTED') OR verification_status IS NULL)
            ORDER BY id ASC
        """
        if limit is not None:
            query += " LIMIT ?"
            yield from connection.execute(query, (max(0, int(limit)),))
        else:
            yield from connection.execute(query)
    finally:
        connection.close()


def load_verified_crops(
    db_path: Path, snapshot_dir: Path, limit: int | None = None
) -> list[VerifiedCrop]:
    """Load verified native/rectified crop references without modifying source files."""
    output: list[VerifiedCrop] = []
    for row in _rows(db_path, limit):
        passage_id = str(row["passage_id"] or "").strip()
        if not passage_id:
            continue
        label = _verified_label(row["plate"], row["corrected_plate"], row["is_correct"])
        if label is None:
            continue

        original = _safe_source_path(snapshot_dir, row["plate_crop_original"])
        selected = _safe_source_path(snapshot_dir, row["plate_crop"])
        variants: list[tuple[str, tuple[str, Path]]] = []
        if original is not None and _valid_image(original[1]):
            variants.append(("native", original))
        if selected is not None and selected[0] != (original[0] if original else None) and _valid_image(selected[1]):
            variants.append(("rectified", selected))

        verification = row["verification_status"] or ("VERIFIED" if row["is_correct"] else "CORRECTED")
        for variant, (source_filename, _) in variants:
            output.append(
                VerifiedCrop(
                    plate_read_id=int(row["id"]),
                    passage_id=passage_id,
                    camera_id=row["camera_id"],
                    label=label,
                    image_variant=variant,
                    source_filename=source_filename,
                    output_filename="",
                    verification=str(verification),
                    timestamp=str(row["timestamp"]),
                    ocr_model=row["ocr_model"],
                )
            )
    return output


def export_verified_manifest(
    db_path: Path, snapshot_dir: Path, output_dir: Path, limit: int | None = None
) -> int:
    """Copy valid verified crops and write a provenance-preserving JSONL manifest."""
    output_dir.mkdir(parents=True, exist_ok=True)
    image_dir = output_dir / "images"
    image_dir.mkdir(exist_ok=True)
    rows = load_verified_crops(db_path, snapshot_dir, limit)
    manifest_path = output_dir / "manifest.jsonl"

    with manifest_path.open("w", encoding="utf-8") as manifest:
        for row in rows:
            output_filename = f"{row.plate_read_id:08d}_{row.image_variant}_{row.source_filename}"
            source = snapshot_dir / row.source_filename
            shutil.copyfile(source, image_dir / output_filename)
            record = asdict(row)
            record["output_filename"] = f"images/{output_filename}"
            manifest.write(json.dumps(record, ensure_ascii=False) + "\n")
    return len(rows)


def main() -> None:
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--db", type=Path, required=True)
    parser.add_argument("--snapshot-dir", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--limit", type=int)
    args = parser.parse_args()
    count = export_verified_manifest(args.db, args.snapshot_dir, args.out, args.limit)
    print(f"exported {count} verified crop variants to {args.out}")


if __name__ == "__main__":
    main()
