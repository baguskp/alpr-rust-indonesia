"""Copy verified, passage-unique local evidence for the offline Rust ALPR benchmark."""
from __future__ import annotations

import json
import math
import shutil
import sqlite3
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Iterable

from PIL import Image

try:
    from .benchmark_utils import is_complete_label
    from .split_character_dataset import assert_no_group_overlap, split_by_passage
except ImportError:  # script execution from tools/ocr_train
    from benchmark_utils import is_complete_label
    from split_character_dataset import assert_no_group_overlap, split_by_passage


@dataclass(frozen=True)
class BenchmarkSample:
    sample_id: str
    passage_id: str
    plate_read_id: int
    camera_id: int | None
    label: str
    verification: str
    timestamp: str
    ocr_model: str | None
    bbox: list[float]
    bbox_provenance: str
    roi: str | None
    source_frame_filename: str
    source_crop_filename: str | None
    frame_path: str
    crop_path: str | None


def _verified_label(plate: str | None, corrected: str | None, is_correct: int | bool) -> str | None:
    value = plate if bool(is_correct) else corrected
    if not value:
        return None
    label = value.strip().upper().replace(" ", "")
    return label if is_complete_label(label) else None


def _source_file(snapshot_dir: Path, value: str | None) -> Path | None:
    if not value or value in {".", ".."} or "/" in value or "\\" in value:
        return None
    if Path(value).name != value:
        return None
    root = snapshot_dir.resolve()
    path = (snapshot_dir / value).resolve()
    try:
        path.relative_to(root)
    except ValueError:
        return None
    return path if path.is_file() else None


def _image_size(path: Path) -> tuple[int, int] | None:
    try:
        with Image.open(path) as image:
            image.verify()
        with Image.open(path) as image:
            return image.size
    except (OSError, ValueError):
        return None


def _parse_bbox(value: str | None, width: int, height: int) -> list[float] | None:
    try:
        box = [float(part.strip()) for part in (value or "").split(",")]
    except ValueError:
        return None
    if len(box) != 4 or not all(math.isfinite(part) for part in box):
        return None
    x1, y1, x2, y2 = box
    if x1 < 0 or y1 < 0 or x2 > width or y2 > height or x2 <= x1 or y2 <= y1:
        return None
    return box


def _rows(db_path: Path, limit: int | None) -> Iterable[sqlite3.Row]:
    uri = f"file:{db_path.resolve().as_posix()}?mode=ro"
    connection = sqlite3.connect(uri, uri=True)
    connection.row_factory = sqlite3.Row
    try:
        query = """
            SELECT pr.id, pr.passage_id, pr.camera_id, pr.plate, pr.corrected_plate,
                   pr.is_correct, pr.verification_status, pr.plate_crop_original,
                   pr.plate_crop, pr.snapshot_image, pr.bbox, pr.timestamp, pr.ocr_model,
                   c.roi
            FROM plate_reads AS pr
            LEFT JOIN cameras AS c ON c.id = pr.camera_id
            WHERE pr.is_correct IS NOT NULL
              AND (pr.verification_status IN ('VERIFIED', 'CORRECTED')
                   OR pr.verification_status IS NULL)
            ORDER BY pr.id ASC
        """
        cursor = (
            connection.execute(query)
            if limit is None
            else connection.execute(query + " LIMIT ?", (max(0, int(limit)),))
        )
        yield from cursor
    finally:
        connection.close()


def _load_tune_overrides(db_path: Path) -> dict[str, str]:
    uri = f"file:{db_path.resolve().as_posix()}?mode=ro"
    connection = sqlite3.connect(uri, uri=True)
    try:
        rows = connection.execute(
            "SELECT key, value FROM settings WHERE key LIKE 'tune.%' ORDER BY key"
        )
        return {key.removeprefix("tune."): value for key, value in rows}
    finally:
        connection.close()


def _load_samples(db_path: Path, snapshot_dir: Path, limit: int | None) -> list[tuple[BenchmarkSample, Path, Path | None]]:
    output: list[tuple[BenchmarkSample, Path, Path | None]] = []
    seen_passages: set[str] = set()
    for row in _rows(db_path, limit):
        passage_id = str(row["passage_id"] or "").strip()
        if not passage_id or passage_id in seen_passages:
            continue
        label = _verified_label(row["plate"], row["corrected_plate"], row["is_correct"])
        frame = _source_file(snapshot_dir, row["snapshot_image"])
        if label is None or frame is None:
            continue
        dimensions = _image_size(frame)
        if dimensions is None:
            continue
        bbox = _parse_bbox(row["bbox"], *dimensions)
        if bbox is None:
            continue

        crop = None
        for filename in (row["plate_crop_original"], row["plate_crop"]):
            candidate = _source_file(snapshot_dir, filename)
            if candidate is not None and _image_size(candidate) is not None:
                crop = candidate
                break
        crop_filename = crop.name if crop else None
        read_id = int(row["id"])
        frame_path = f"frames/read_{read_id:08d}{frame.suffix.lower() or '.img'}"
        crop_path = f"crops/read_{read_id:08d}{crop.suffix.lower()}" if crop else None
        sample = BenchmarkSample(
            sample_id=f"read-{read_id}",
            passage_id=passage_id,
            plate_read_id=read_id,
            camera_id=row["camera_id"],
            label=label,
            verification=row["verification_status"]
            or ("VERIFIED" if bool(row["is_correct"]) else "CORRECTED"),
            timestamp=str(row["timestamp"]),
            ocr_model=row["ocr_model"],
            bbox=bbox,
            bbox_provenance="historical detector bbox; not independently reviewed",
            roi=row["roi"],
            source_frame_filename=frame.name,
            source_crop_filename=crop_filename,
            frame_path=frame_path,
            crop_path=crop_path,
        )
        output.append((sample, frame, crop))
        seen_passages.add(passage_id)
    return output


def _ensure_safe_empty_output(output_dir: Path, db_path: Path, snapshot_dir: Path) -> None:
    output = output_dir.resolve()
    source_roots = (db_path.resolve().parent, snapshot_dir.resolve())
    if any(output == root or root in output.parents for root in source_roots):
        raise ValueError("output directory must be outside the database and snapshot source directories")
    if output.exists() and (not output.is_dir() or any(output.iterdir())):
        raise ValueError("output directory must be empty to avoid overwriting an existing dataset")


def _write_manifest(path: Path, rows: Iterable[dict[str, object]]) -> None:
    path.write_text(
        "".join(json.dumps(row, ensure_ascii=False) + "\n" for row in rows),
        encoding="utf-8",
    )


def export_benchmark_dataset(
    db_path: Path,
    snapshot_dir: Path,
    output_dir: Path,
    seed: int = 20261222,
    limit: int | None = None,
) -> int:
    """Export one verified full-frame/bbox sample per passage using read-only SQLite."""
    db_path = Path(db_path)
    snapshot_dir = Path(snapshot_dir)
    output_dir = Path(output_dir)
    if not db_path.is_file() or not snapshot_dir.is_dir():
        raise ValueError("database and snapshot directory must exist")
    _ensure_safe_empty_output(output_dir, db_path, snapshot_dir)
    rows = _load_samples(db_path, snapshot_dir, limit)
    tune_overrides = _load_tune_overrides(db_path)

    output_dir.mkdir(parents=True, exist_ok=True)
    for sample, frame, crop in rows:
        frame_target = output_dir / sample.frame_path
        frame_target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(frame, frame_target)
        if crop is not None and sample.crop_path is not None:
            crop_target = output_dir / sample.crop_path
            crop_target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(crop, crop_target)

    records = [asdict(sample) for sample, _, _ in rows]
    _write_manifest(output_dir / "manifest.jsonl", records)
    splits = split_by_passage(records, seed=seed, fractions=(0.70, 0.15, 0.15))
    assert_no_group_overlap(splits)
    for name, split_rows in splits.items():
        _write_manifest(output_dir / f"{name}.jsonl", split_rows)
    (output_dir / "split_report.json").write_text(
        json.dumps(
            {
                "seed": seed,
                "fractions": {"train": 0.70, "val": 0.15, "test": 0.15},
                "samples": len(records),
                "passages": len({row["passage_id"] for row in records}),
                "split_counts": {name: len(split_rows) for name, split_rows in splits.items()},
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    (output_dir / "run_config.json").write_text(
        json.dumps({"tune_overrides": tune_overrides}, indent=2) + "\n",
        encoding="utf-8",
    )
    return len(records)


def main() -> None:
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--db", type=Path, required=True)
    parser.add_argument("--snapshot-dir", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--seed", type=int, default=20261222)
    parser.add_argument("--limit", type=int)
    args = parser.parse_args()
    count = export_benchmark_dataset(args.db, args.snapshot_dir, args.out, args.seed, args.limit)
    print(f"exported {count} passage-unique benchmark samples to {args.out}")


if __name__ == "__main__":
    main()
