# VISTA ALPR model profiles and offline benchmark

This workflow compares detector/OCR pairs without replacing the running model. Profile A remains the default. Candidate artifacts and reports stay outside the repository and production model/database/snapshot volumes. Do not deploy or push benchmark candidates.

## Profiles and artifact provenance

| Profile | Detector | OCR | Purpose |
|---|---|---|---|
| A | bundled YOLO26n | bundled PP-OCRv6 Small | default baseline |
| B | optional YOLO26s | bundled PP-OCRv6 Small | detector experiment |
| C | bundled YOLO26n | optional PP-OCRv6 Medium | OCR experiment |
| D | optional YOLO26s | optional PP-OCRv6 Medium | combined experiment |

Model profiles select defaults only. Saved OCR Settings take precedence, then explicit model-path overrides, then profile paths. The Rust benchmark accepts explicit `--detector-model`, `--ocr-model`, and `--ocr-dict` arguments for controlled candidate runs. Startup does not download models. Missing or invalid profile artifacts follow the normal baseline fallback and the prediction file records both requested and effective profiles.

Verified candidate artifacts (keep these in a separate, read-only directory):

- `number-plate-yolo26s.onnx` — SHA-256 `cb62fb50e17b4d186e97f668f88e0f621e1c779392cf6486faa0c47cf9d3fe1a`; Ultralytics Platform model/dataset declare **AGPL-3.0**. Export is end-to-end `[1,300,6]` at 640×640.
- PP-OCRv6 Medium ONNX — SHA-256 `d586cb851b35391d1dda84ff6ff387752ba25ec1ad79a9ad7ea60b1e44765c1b`; the local artifact is named `PP-OCRv6_medium.onnx` (the profile default path is `PP-OCRv6_medium_rec.onnx`). The official PaddleOCR model card declares **Apache-2.0**; its inference archive SHA-256 is `4eecc1c6a4623765042e6fc15446da0da110b7d875b6b72b2d351d2b2dbd4da6`.

The source baseline artifacts and hashes are recorded in the approved [design spec](superpowers/specs/2026-12-22-vista-alpr-model-profiles-and-offline-benchmark-design.md). Verify any locally staged file before use; the benchmark records the actual SHA-256 and provider labels.

## Read-only evidence export

Export one eligible verified/corrected read per passage. The SQLite database and snapshot directory are opened read-only; the output directory must be fresh and outside both source directories. The exporter copies evidence and writes `manifest.jsonl`, deterministic passage-grouped `train.jsonl`/`val.jsonl`/`test.jsonl`, `split_report.json`, and a read-only copy of saved `tune.*` settings in `run_config.json`.

```bash
python tools/ocr_train/export_alpr_benchmark_dataset.py \
  --db /path/to/read-only/anpr.db \
  --snapshot-dir /path/to/read-only/snapshots \
  --out /path/to/temp/vista-benchmark \
  --seed 20261222
```

A sample requires a human-verified complete RI label, passage ID, decodable full-frame evidence, and a valid stored bbox. Crops are copied when available. The stored bbox is explicitly marked as a historical detector prelabel; it is **not** independent ground truth. Train/validation/test assignment is by passage ID, so multiple reads from a passage cannot leak across splits. The all-sample `manifest.jsonl` is used for this comparison because the public candidate models were not trained on VISTA data; the split files are for later training/validation only.

## Offline Rust inference

The benchmark entry point is selected before database initialization. It reads only the specified manifest/images and writes only the requested predictions file; it does not start cameras, tracking, persistence, gates, webhooks, or event services. The benchmark uses the production `LprPipeline`, raw OCR output, `prepare_ocr_crop`, detector preprocessing, current camera ROI, and exported tuning overrides.

```text
alpr_backend --benchmark --manifest <manifest.jsonl> --out <predictions.jsonl> \
  --profile A|B|C|D [--detector-model <path>] [--ocr-model <path>] [--ocr-dict <path>]
```

A one-shot container invocation should mount the copied dataset and candidate directory read-only, and only the output directory read/write. Build the backend image without starting the Compose service, then run the image directly with `--network none`; do **not** use `docker compose run` because it may attach configured production volumes. Example from Git Bash, assuming the locally built image is `tilapia-backend`:

```bash
# Candidate directory contains only the optional ONNX files; output is a fresh Temp directory.
MSYS_NO_PATHCONV=1 docker run --rm --network none \
  --entrypoint /usr/local/bin/alpr_backend \
  -v "$(cygpath -w /path/to/temp/vista-benchmark):/bench:ro" \
  -v "$(cygpath -w /path/to/temp/vista-candidates):/models:ro" \
  -v "$(cygpath -w /path/to/temp/vista-results):/out:rw" \
  tilapia-backend --benchmark --manifest /bench/manifest.jsonl \
  --out /out/profile-b.jsonl --profile B \
  --detector-model /models/number-plate-yolo26s.onnx
```

Run A–D to separate files. For C, pass `--ocr-model /models/PP-OCRv6_medium.onnx`; for D pass both candidate paths. Use A without candidate overrides for the bundled baseline. If the dataset export contains saved OCR model overrides, profile resolution preserves them unless an explicit benchmark model argument replaces them.

Each JSONL row contains one passage, human truth, historical bbox provenance, OCR-only and end-to-end raw/normalized predictions, confidence, latency, detection count/candidates, profile fallback details, model hashes, selected provider labels, preprocessing settings, and split seed/counts. End-to-end candidate association is ordered by IoU to the historical machine bbox; that association is diagnostic only, not a detector accuracy label.

## Reports

```bash
python tools/ocr_train/report_alpr_benchmark.py \
  --input /path/to/results/profile-a.jsonl \
  --input /path/to/results/profile-b.jsonl \
  --input /path/to/results/profile-c.jsonl \
  --input /path/to/results/profile-d.jsonl \
  --out /path/to/results/summary
```

This writes `summary.json`, `summary.csv`, `summary.md`, and `summary.confusion.csv`. It includes raw/normalized exact match, CER, normalized per-character confusion matrices, prediction coverage/confidence, p50/p95 latency, positive-frame detection coverage, end-to-end exact/CER/no-detection rate, model hashes, actual detector/OCR provider labels, preprocessing, split seed/counts, and fallback counts.

Detection **mAP, precision, recall, and F1 are unavailable** until independent human-reviewed box labels exist. The exported historical boxes are machine prelabels, and this verified set contains positive passages only, so positive-frame coverage is not detector recall and cannot establish false-positive precision. Do not report it as mAP/recall.

## Detector fine-tune/export layout

Use independently reviewed YOLO-format boxes for any fine-tuning. Keep source passages grouped before producing the training set, and never put frames from the same passage in different splits. A minimal Ultralytics layout is:

```text
reviewed-plates/
  data.yaml
  images/{train,val,test}/<frame>.jpg
  labels/{train,val,test}/<frame>.txt
```

Each label file contains normalized `class x_center y_center width height` values; this detector has one class (`plate`, class id 0). `data.yaml` points to the three image directories and declares `names: [plate]`. Review boxes manually—do not silently promote stored production bboxes to ground truth.

The existing trainer preserves legacy NMS export by default. For YOLO26's native end-to-end export, use `--end2end` so Ultralytics is not passed the unsupported `nms=True` option:

```bash
python tools/train_plate.py --data /path/to/reviewed-plates/data.yaml \
  --model yolo26s.pt --epochs 50 --imgsz 640 --device 0 --end2end \
  --project /path/to/temp/vista-training
python tools/check_model.py /path/to/best.onnx
```

Keep the resulting checkpoint/ONNX outside `backend/models` and outside production data/model volumes. Export/contract validation is not approval to replace profile A.

## Interpretation and safety

- CPU is the production-comparable benchmark path on the current Kiri runtime. Do not assume CUDA availability; provider labels report the successful configured session attempt, not proof every ONNX node ran there.
- OCR-only uses the stored full-frame bbox and production crop preparation. It is useful for OCR comparison but inherits machine-prelabel selection bias.
- End-to-end is full-frame with the current camera ROI and reports detector coverage separately. It is not independent box evaluation.
- Compare runs only when sample manifest, preprocessing/tuning, provider, and model hashes match. Preserve the JSONL and reports with the exact artifacts used.
- No production model file, database, or snapshot is to be changed by this workflow. No deployment or push is part of the benchmark.

## Rejected experiments (2026-12-23)

Same 665-sample manifest, CPU-only, read-only dataset; predictions and reports kept in Temp.

| Experiment | OCR exact | E2E exact | Best-box mean IoU | Decision |
|---|---:|---:|---:|---|
| Baseline profile A | 18.5% | 15.8% | 0.917 | Reference |
| `PLATE_TILE_GRID=2` (2x2 ROI tiles) | 18.5% | 12.5% | 0.815 | Rejected: lower E2E exact and worse box alignment |
| OCR on rectified crop (profile A) | 20.0% | n/a | n/a | Rejected for production OCR |
| Baseline with deployed `PP-OCRv4_history_corrected.onnx` | 72.9% | n/a | n/a | Reference |
| OCR on rectified crop with deployed OCR | 54.9% | n/a | n/a | Rejected: fine-tuned OCR expects the Rust crop framing |

Notes:

- Tiling is already implemented in `LprPipeline::detect_any`; it only needs `PLATE_TILE_GRID`. It was not enabled.
- Rectified-crop OCR was tested by rebuilding a manifest whose frame is the rectified crop; 459/665 samples produced a quadrilateral with the production evidence crop framing and the rest fell back to the original crop.
- Rectification helps only the bundled PP-OCRv6 crop model and hurts the deployed history-corrected model (25 fixed vs 138 broken reads). OCR continues to read the Rust crop.
