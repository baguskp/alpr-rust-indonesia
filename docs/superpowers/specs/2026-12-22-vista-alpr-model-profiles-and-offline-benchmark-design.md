# VISTA ALPR Model Profiles and Offline Benchmark Design

**Status:** Proposed for review

**Date:** 2026-12-22

## Goal

Add opt-in, validated ALPR model profiles and an offline, passage-safe benchmark without changing the production Rust/ONNX Runtime/GStreamer architecture, writing to production data during evaluation, or deploying/pushing candidate models.

## Constraints

- Profile A is the default and represents the deployed baseline: YOLO26n + PP-OCRv6 Small.
- Profiles B/C/D are explicit experiments: YOLO26s + Small, YOLO26n + Medium, and YOLO26s + Medium.
- Preserve existing per-camera engines and saved OCR model selections. A persisted `tune.PLATE_OCR_MODEL` / `tune.PLATE_OCR_DICT` remains higher priority than the profile OCR defaults. Explicit model-path environment overrides remain supported.
- A requested candidate that is missing or fails contract validation, load, or warm-up falls back to the complete baseline pair and logs the requested/effective profile and reason. A baseline that cannot load or warm up prevents backend startup; the service must not report healthy while inference is unavailable.
- Do not fetch models during backend startup. Do not edit production database/snapshot volumes, replace active model files, deploy, or push.
- Preview/events, history, voting, deduplication, correction, webhook and gate behavior remain unchanged.
- Model/provider measurements identify the actual execution provider. CPU is the production-comparable path on the current Kiri runtime; CUDA is not assumed available.

## Approaches considered

1. **Keep current models only and prepare training assets.** Safest, but does not measure the requested public YOLO26s and official PP-OCRv6 Medium candidates.
2. **Install candidate weights as the new production defaults.** Rejected: there is no VISTA acceptance result yet, and the preliminary VISTA probe shows the YOLO26s candidate is weaker/slower than the current detector.
3. **Recommended: add four opt-in profiles, keep A as default, validate/fallback at startup, and benchmark locally before any deployment.** This allows controlled comparison and rollback while preserving the production architecture.

## Candidate provenance and verified contracts

### Baseline

- Detector: `backend/models/number-plate-yolo26n.onnx`, SHA-256 `14ae1adf4daea02185e143d54379eafd56eedd3608716196a11b6840bf14d152`.
- OCR: `backend/models/PP-OCRv6_small_rec_onnx.onnx`, SHA-256 `5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634`.
- Dictionary: `backend/models/ppocrv6_dict.txt`, 18,708 character lines. Its character sequence matches the official PaddleOCR v6 dictionary; byte hashes differ because the repository copy uses Windows line endings.
- The active local database currently selects PP-OCRv6 Small. Compose's fallback currently names `rec_plat.onnx` and `charset_nospace.txt`; profile A resolves this documented/runtime discrepancy by using PP-OCRv6 Small when no explicit OCR override exists. This intentionally changes clean-install Compose fallback behavior; the current local database's saved Small override remains unchanged.

### YOLO26s plate detector candidate

- Public Ultralytics Platform model: [number-plate-yolo26s](https://platform.ultralytics.com/muhammadrizwanmunawar/number-plate-detection/number-plate-yolo26s), model ID `69a666fd4459b2b8046a3198`.
- Source model is Ultralytics YOLO26s, single class `plate`; its linked public dataset describes 15,000+ training images. Model and dataset declare AGPL-3.0. Platform-reported validation metrics are precision 0.9763, recall 0.9615, mAP50 0.9873 and mAP50-95 0.7347; these are source-reported, not VISTA measurements.
- Downloaded checkpoint SHA-256: `3c54fcc2df749e474c3e54757c9c826ee0e1637340838d65144b2e187e409b00` (20,317,445 bytes). It was converted in a temporary container using Ultralytics 8.4.92. The export is end-to-end; Ultralytics rejects the `nms=True` option for YOLO26 and emits `[1,300,6]`, which matches the Rust detector's current output contract.
- Exported ONNX SHA-256: `cb62fb50e17b4d186e97f668f88e0f621e1c779392cf6486faa0c47cf9d3fe1a` (38,166,848 bytes). Input is fixed 640×640 RGB NCHW; output is end-to-end `[1,300,6]`.
- The dataset card does not establish an Indonesian/SEA domain. Keep this as an experimental profile only; do not treat source-reported metrics as an acceptance result.

### PP-OCRv6 Medium candidate

- Official PaddleOCR model card: [PaddlePaddle/PP-OCRv6_medium_rec](https://huggingface.co/PaddlePaddle/PP-OCRv6_medium_rec), Apache-2.0. Official config: [PP-OCRv6_medium_rec.yml](https://github.com/PaddlePaddle/PaddleOCR/blob/main/configs/rec/PP-OCRv6/PP-OCRv6_medium_rec.yml). Official inference archive: [PP-OCRv6_medium_rec_infer.tar](https://paddle-model-ecology.bj.bcebos.com/paddlex/official_inference_model/paddle3.0.0/PP-OCRv6_medium_rec_infer.tar).
- Official archive SHA-256: `4eecc1c6a4623765042e6fc15446da0da110b7d875b6b72b2d351d2b2dbd4da6` (76,851,200 bytes).
- Converted in a temporary container using PaddlePaddle 3.3.1 and Paddle2ONNX 2.1.0. ONNX SHA-256: `d586cb851b35391d1dda84ff6ff387752ba25ec1ad79a9ad7ea60b1e44765c1b` (76,555,610 bytes). ONNX Runtime reports input `[N,3,48,W]` and CTC output `[N,T,18710]`; the output vocabulary matches the existing PP-OCRv6 dictionary contract.
- Paddle's generic OCR documentation reports 83.2% recognition accuracy for Medium, but this is not a plate-specific or VISTA metric.

## Runtime profile behavior

| Profile | Detector | OCR | State |
|---|---|---|---|
| A (default) | bundled YOLO26n | bundled PP-OCRv6 Small | baseline |
| B | optional data-volume YOLO26s ONNX | bundled PP-OCRv6 Small | experimental |
| C | bundled YOLO26n | optional data-volume PP-OCRv6 Medium ONNX | experimental |
| D | optional data-volume YOLO26s ONNX | optional data-volume PP-OCRv6 Medium ONNX | experimental |

- Select with `ALPR_MODEL_PROFILE=A|B|C|D`; default A. Models are not copied into the repository or installed into production volumes. Optional candidates use the existing persistent model-data directory; missing files cause the documented baseline fallback.
- Resolution order for OCR is saved Settings/DB override, explicit `PLATE_OCR_MODEL`/`PLATE_OCR_DICT` environment override, then the selected profile defaults. The explicit detector environment path similarly overrides the profile default. Compose must stop injecting the old `rec_plat`/detector defaults as if they were user overrides, while preserving non-empty `.env` values.
- Startup validates one float32 NCHW detector input, 640-compatible dimensions, `[N,K,6]` end-to-end output, one float32 OCR input with height 48, CTC `[N,T,C]` output and `C == dictionary lines + blank + space`. It runs a small inference warm-up before accepting requests.
- Configured CUDA/OpenVINO provider failure falls back to CPU with a warning. Candidate failure falls back to profile A defaults while retaining valid explicit user overrides; a failing OCR override is ignored for that startup and the bundled Small OCR is tried without changing the saved setting. Startup fails if the baseline detector or baseline OCR cannot initialize.
- Startup logs record requested/effective profile, effective model filenames, OCR override presence, fallback reason, and provider. Existing APIs remain unchanged; profile selection requires backend restart.

## Offline benchmark and dataset behavior

- Add an offline benchmark entry point that instantiates the same Rust `LprPipeline` used by the application. It reads an explicit manifest and image files, and never initializes the DB, camera supervisor, event persistence, actions, gate, or webhook paths.
- Dataset construction reads SQLite using read-only mode and copies only eligible local evidence to the requested output directory. A sample requires human verification, a complete RI plate label, a decodable local crop/frame, and a non-null `passage_id`; include at most one chosen row per passage. Split any training/validation/test manifests by passage ID with a fixed seed. Never use detector-generated stored boxes as independently human-annotated ground truth.
- Recognition metrics: sample count, raw exact match, normalized exact match using production plate normalization, CER, per-character confusion matrix, confidence/coverage, and p50/p95 latency.
- Detection metrics (precision/recall/F1/mAP at IoU thresholds) are emitted only when independent human-reviewed box labels are supplied. Without those labels, report the metric as unavailable and optionally report positive-frame detection coverage separately; do not call coverage mAP/recall.
- End-to-end metrics use full-frame positive samples and the selected camera ROI, with one evaluation item per passage. Report exact plate match, character error, no-detection rate, latency, and explicitly state that this positive-only set cannot establish false-positive precision. Do not exercise tracking side effects or operational actions.
- Write JSON, CSV, and Markdown reports. Include profile/model hashes, execution provider, preprocessing parameters, split seed and counts, and unavailable metrics. Reports and copied datasets stay in a caller-selected offline output directory.

## Detection training assets

- Keep the current detector as the default. Extend the existing `tools/train_plate.py` workflow to support YOLO26s fine-tuning/export and document the VISTA dataset layout and passage-grouped split.
- Saved runtime bboxes may be exported only as machine-generated prelabels for human annotation, never silently treated as ground truth. The production database's existing boxes are not a substitute for manual detector labels.
- The trainer must export an ONNX model whose output contract is `[1,K,6]` and run `tools/check_model.py`/runtime contract validation. No training is part of the profile rollout until the box labels are independently reviewed.

## Preliminary local probe (not final acceptance)

A read-only Python/ONNX Runtime CPU probe used 667 verified passage IDs, current camera ROIs, and stored original crops. It is not the final Rust benchmark: preprocessing was reimplemented in Python, the live DB was queried directly, and independent full-frame box labels are absent.

| Pair / metric | Probe result |
|---|---:|
| Small OCR-only: normalized exact / CER / median | 12.14% / 54.22% / 13 ms |
| Medium OCR-only: normalized exact / CER / median | 16.19% / 47.43% / 491 ms |
| YOLO26n + Small: positive-frame coverage / end-to-end exact / p95 | 95.35% / 16.64% / 80 ms |
| YOLO26s + Small: positive-frame coverage / end-to-end exact / p95 | 78.71% / 12.59% / 159 ms |
| YOLO26n + Medium: end-to-end exact / p95 | 18.74% / 1,119 ms |
| YOLO26s + Medium: positive-frame coverage / end-to-end exact / p95 | 78.71% / 15.44% / 902 ms |

These results argue against replacing the detector and show a substantial CPU latency cost for Medium. They are directional only; the formal Rust benchmark must reproduce them before any recommendation. Detection mAP was not computed.

## Verification and rollback

- Unit-test profile precedence, invalid profile names, ONNX contracts, warm-up failure, candidate fallback, baseline startup failure, and provider fallback.
- Run Rust tests in the supported Linux/container environment, Python benchmark/tool tests, and backend/frontend production builds. Run the final offline benchmark with an immutable manifest and report real outputs.
- Do not run `docker compose up`, install model files into mounted production volumes, deploy, or push.
- Rollback is `ALPR_MODEL_PROFILE=A` (or restore the prior environment); no schema migration is needed. Existing OCR Settings overrides remain untouched. If baseline model files themselves are changed in the future, restore the previous files and hashes before restart.
