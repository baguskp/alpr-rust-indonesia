# VISTA ALPR model profiles and offline benchmark implementation plan

> **For agentic workers:** Execute this plan with the `executing-plans` skill. Use test-driven development: add a failing test, run it, implement the smallest change, rerun it. Keep all model artifacts and benchmark output outside the repository and production volumes. Do not deploy or push.

**Goal:** Add the approved A–D Rust model profiles and a read-only, passage-safe offline benchmark using the production `LprPipeline`; retain profile A as default and fail startup if its model pair cannot load/warm up.

**Architecture:** Resolve profile defaults plus saved OCR/environment overrides in one Rust module. Construct and validate ONNX sessions with explicit provider attempts; warm the selected pair before starting the LPR worker. Add a `--benchmark` early CLI path that does not initialize DB or camera/event services. A Python exporter makes a read-only evidence copy and passage-grouped manifests; Rust emits per-sample predictions; a Python report tool calculates metrics. Model candidates stay external.

**Scope boundaries:** Preserve APIs, saved OCR settings, and per-camera engine selection. No schema changes, inference-time downloads, production volume writes, detector ground-truth claims from stored boxes, model installation, deployment, or push. Do not touch the existing unrelated worktree changes.

## Task 1: Add profile resolution and make profile A the clean-install default

**Files:** `backend/src/lpr/model_profile.rs` (new), `backend/src/lpr/mod.rs`, `backend/src/handlers/ocr_train.rs`, `docker-compose.yml`, `backend/src/lpr/model_profile.rs` tests.

1. Add unit tests first for profile parsing and effective path resolution:
   - absent profile resolves to A; `A`–`D` parse case-insensitively; unknown names return a configuration error;
   - defaults map to A = bundled YOLO26n + bundled PP-OCRv6 Small, B = data-volume YOLO26s + Small, C = YOLO26n + data-volume PP-OCRv6 Medium, D = YOLO26s + Medium;
   - non-empty `PLATE_DETECTOR_MODEL`, `PLATE_OCR_MODEL`, and `PLATE_OCR_DICT` overrides replace only their corresponding profile defaults; blank Compose values are ignored;
   - saved OCR DB overrides arrive through `config::get` and retain precedence over environment/profile defaults.
2. Run the focused Rust tests and confirm the new tests fail before implementation.
3. Implement the small resolver API (`ProfileId`, `ModelPaths`, and path-resolution helpers) and register it in `lpr/mod.rs`. Keep candidate paths under `/app/data/models` (relative `data/models` for the current `/app` working directory): `number-plate-yolo26s.onnx` and `PP-OCRv6_medium_rec.onnx`; Medium uses `models/ppocrv6_dict.txt`.
4. Change `docker-compose.yml` to pass `ALPR_MODEL_PROFILE=${ALPR_MODEL_PROFILE:-A}` and pass detector/OCR model variables as empty-by-default values, so Compose does not disguise the former `rec_plat` defaults as user overrides. Filter blank values in the resolver. Do not change non-empty `.env` values.
5. Update `handlers/ocr_train.rs::active_model_path` to report the effective OCR profile default when there is no saved/environment override, while leaving model selection and persisted settings untouched.
6. Run the focused profile tests plus `git diff --check`; inspect Compose interpolation with and without overrides. Commit only these task files as `feat: resolve ALPR model profiles`.

## Task 2: Validate ONNX contracts, provider selection, fallback, and startup readiness

**Files:** `backend/src/lpr/utils.rs`, `backend/src/lpr/detection.rs`, `backend/src/lpr/recognition.rs`, `backend/src/lpr/pipeline.rs`, `backend/src/lpr/model_profile.rs`, `backend/src/lpr/system.rs`, `backend/src/main.rs`.

1. Add tests first for pure contract validators and fallback ordering:
   - detector accepts float32 NCHW compatible with 640×640 and end-to-end `[N,K,6]`; reject wrong rank/type/size/output width;
   - OCR accepts float32 `[N,3,48,W]` and CTC `[N,T,dict_lines+2]`; reject bad height/type/vocabulary size;
   - attempt requested profile with its overrides, then baseline A with still-valid overrides, then A defaults; A load/warm-up failure returns an error;
   - provider attempts are deterministic and CPU is always the final fallback.
2. Run the focused Rust tests and verify they fail first.
3. Implement session contract checks before inference. Use the actual ONNX `Session::inputs()/outputs()` metadata, preserving the detector input name and output name used by existing inference. Keep `PaddleOcr` vocabulary sizing aligned with blank and trailing-space entries.
4. Replace silent provider registration with explicit provider attempts: configured OpenVINO/CUDA are attempted strictly, then CPU. Record the session provider selected by successful session creation for detector and OCR separately; include a log note that ORT may place unsupported nodes on CPU. Do not claim CUDA based only on environment availability.
5. Add `LprPipeline::warm_up` with a small valid RGB frame/crop; test model runs against bundled ONNX artifacts in the final integration check.
6. Load and warm the profile before binding the HTTP listener or starting cameras. Pass the already-loaded pipeline and its effective model identity into `start_lpr_system`; remove the worker's `expect`-based model construction. Log requested/effective profile, model filenames, provider labels, override presence, and fallback reason. If the baseline cannot load or warm up, return an error from `main` so `/api/ready` is never served as healthy.
7. Run focused contract/profile tests and container Rust tests. Confirm profile A starts with bundled models; force a missing candidate and verify a logged fallback to A; force bad baseline paths and verify the process exits before opening the server. Commit only touched runtime files as `feat: validate ALPR model startup`.

## Task 3: Export a read-only, one-sample-per-passage benchmark dataset

**Files:** `tools/ocr_train/export_alpr_benchmark_dataset.py` (new), `tools/ocr_train/test_export_alpr_benchmark_dataset.py` (new), reuse `benchmark_utils.py` and `split_character_dataset.py` where appropriate.

1. Add Python `unittest` fixtures for a temporary SQLite schema and images. Cover verified/corrected labels, incomplete labels, missing/invalid images, path traversal, missing passage IDs, duplicate reads within one passage, frame/crop selection, read-only source DB behavior, and output-path rejection inside source directories. Run tests and verify failure first.
2. Implement a SQLite URI `mode=ro` exporter. Select only human-verified complete RI labels; pick one deterministic eligible row per passage; copy crop/full-frame evidence into the output directory without modifying sources. Include sample/passage IDs, label, original evidence filenames, timestamp, camera/verification/model provenance, stored bbox provenance marked as machine-generated, camera ROI, and relative copied paths in JSONL.
3. Emit deterministic train/val/test manifests using the fixed seed and the existing passage-group splitter. Ensure one passage cannot cross splits. Keep a benchmark manifest containing all selected rows too, because the public candidate models were not trained on VISTA data; reports must distinguish this pretraining-independent comparison from any later fine-tuned model evaluation.
4. Run the new exporter tests and existing OCR dataset/split tests. Commit only the exporter and tests as `feat: export passage-safe ALPR benchmark data`.

## Task 4: Add a Rust offline benchmark entry point using production preprocessing

**Files:** `backend/src/lpr/benchmark.rs` (new), `backend/src/lpr/mod.rs`, `backend/src/lpr/pipeline.rs`, `backend/src/main.rs`.

1. Add tests first for strict manifest parsing, required passage/sample/label fields, relative-path containment under the dataset root, valid ROI/bbox parsing, and output path handling. Verify the benchmark argument branch is selected before DB initialization.
2. Expose one narrow raw-recognition method on `LprPipeline` so benchmark predictions retain OCR text even when production plate normalization rejects it. Keep the production candidate/event code using the same OCR implementation.
3. Implement `alpr_backend --benchmark --manifest <jsonl> --out <predictions.jsonl> --profile A|B|C|D [--detector-model ...] [--ocr-model ...] [--ocr-dict ...]`. Enter this path immediately after dotenv/logging, before `db::init_db`. It reads only the specified manifest/images and writes only the requested output.
4. For OCR-only metrics, use the recorded production bbox on the copied full frame and the same `prepare_ocr_crop` helper, clearly marking that bbox as a historical machine prelabel rather than independent ground truth. If a frame/bbox is unavailable, record OCR-only as unavailable for that sample rather than silently substituting a different crop contract. For end-to-end, call `detect_plate_crops_from_rgb` with the copied frame/current camera ROI and OCR each returned crop; do not call tracking, persistence, gate, webhook, or event code.
5. Emit one JSONL prediction row per passage with truth, raw/normalized prediction, confidence, OCR-only/end-to-end latency, detection count/boxes, profile/effective model paths and provider labels, and explicit unavailable reasons. Do not aggregate benchmark predictions into production tables.
6. Run unit tests, then test `--help`/manifest error paths in a one-shot container. Hash the source DB/snapshot files before/after a smoke run and verify they are unchanged. Commit only Rust benchmark-related files as `feat: add offline Rust ALPR benchmark`.

## Task 5: Produce JSON, CSV, and Markdown benchmark reports

**Files:** `tools/ocr_train/report_alpr_benchmark.py` (new), `tools/ocr_train/test_report_alpr_benchmark.py` (new).

1. Add tests first for exact match, normalized exact match, CER, no-detection rate, latency quantiles, confusion-matrix alignment, missing modality values, empty input, and profile/hash/provider metadata.
2. Implement a standard-library report tool reading prediction JSONL and writing JSON, CSV, and Markdown. Include sample counts, raw/normalized exact match, CER, per-character confusion matrix, confidence/coverage, p50/p95, positive-frame detection coverage, end-to-end exact/CER/no-detection, model hashes, actual selected provider labels, preprocessing values, split seed/counts, and explicit `mAP/precision/recall/F1: unavailable` unless independent human box labels exist. State that positive-only frames cannot establish false-positive precision.
3. Run the report tests and existing relevant Python tests. Commit only report code/tests as `feat: report ALPR benchmark metrics`.

## Task 6: Support YOLO26s fine-tuning/export and document annotation requirements

**Files:** `tools/train_plate.py`, `tools/test_train_plate.py` (new), `docs/VISTA_ALPR_BENCHMARK.md` (new).

1. Add tests first around export option selection: legacy YOLO retains `nms=True`; YOLO26 end-to-end export skips the unsupported NMS argument while preserving fixed 640 input and opset 12.
2. Make `tools/train_plate.py` expose an explicit end-to-end export option suitable for `--model yolo26s.pt`; retain existing defaults/legacy behavior. Mock Ultralytics in unit tests so no training/download happens.
3. Document the profile table, commands, external candidate artifact names/hashes/licenses, read-only export and one-shot container benchmark flow, the dataset YAML/images/labels layout, fixed-seed passage grouping, independent human box-review requirement, and no deployment/push. Explain stored production boxes are only prelabels and no mAP can be claimed until boxes are independently reviewed.
4. Run trainer tests and `python tools/check_model.py` only against already-local, temporary candidate artifacts. Commit only trainer, tests, and documentation as `docs: document VISTA detector benchmark workflow`.

## Task 7: Run final verification and the actual CPU benchmark without deployment

1. Run all backend tests via the repository's Linux-container recipe (`SQLX_OFFLINE=true cargo test --locked`) and relevant Python tests. Run formatting/check commands available in that container. Do not modify unrelated files.
2. Export the benchmark dataset from read-only source mounts into a fresh Temp directory. Verify `PRAGMA`/filesystem writes do not touch source volumes and verify the manifest is passage-unique and deterministic.
3. Run A–D with the Rust benchmark against CPU using the verified local candidate artifacts mounted read-only. Keep outputs in Temp, not in the repository or production volumes. Do not use `docker compose up`.
4. Generate reports; record exact counts, SHA-256, selected provider, raw/normalized exact, CER, positive-frame coverage, e2e metrics, latency, and unavailable detection metrics. Compare the Rust results to the earlier Python screening probe, explain preprocessing/sample-count differences, and make no model replacement recommendation unsupported by this benchmark.
5. Run `git diff --check`, inspect the final diff/status, and verify only task files are in the new commits. Do not push or deploy.
