# VISTA YOLO Character OCR Experiment Implementation Plan

> **Status 23 Dec 2026 (archived):** The experiment remains offline-only and data-blocked; the **Character OCR** tab is hidden from dashboard navigation. Backend/data tooling is retained as archive and is not part of the active ONNX Sequence OCR training path.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the offline dataset, annotation-validation, inference, model-contract, split, and benchmark tooling for a separate 36-class YOLO character detector without changing VISTA production recognition.

**Architecture:** Keep the current `PlateCandidate` and production Rust path unchanged. Add focused Python offline tools under `tools/ocr_train/`: verified manifest export, reviewed YOLO annotation import, geometry decoding, passage-safe splitting, bbox-aware augmentation, ONNX contract validation, and comparative benchmarking. The trained model is an external experiment artifact and is not bundled or activated by this plan.

**Tech Stack:** Python 3.10+, standard library, Pillow, OpenCV, NumPy, ONNX Runtime, existing VISTA benchmark helpers, optional external YOLOX checkout for training/export.

**Spec:** `docs/superpowers/specs/2026-12-20-yolo-character-ocr-experiment-design.md`

## Global Constraints

- Production Sequence OCR remains authoritative and unchanged.
- `YOLO_CHAR_ENABLED=false` remains the default.
- Missing experimental model must not prevent VISTA from starting.
- Only operator-verified complete plate labels may enter the dataset manifest.
- Full-plate verification does not verify character bounding boxes.
- Equal-width character segmentation is never a final training label.
- Train/validation/test splits are grouped by `passage_id`; related crops never cross splits.
- Original evidence remains immutable; derived crops are recorded as variants.
- No automatic model promotion, retraining, correction-memory update, gate, webhook, or history mutation.
- No frontend redesign or production API compatibility break.
- Every skipped or failed benchmark sample is reported, not silently discarded.

---

## File Map

### New files

- `tools/ocr_train/character_dataset.py` — read-only verified-crop manifest export and label eligibility.
- `tools/ocr_train/character_annotations.py` — class map, reviewed annotation import, YOLO label validation.
- `tools/ocr_train/character_geometry.py` — bbox validation, NMS, row clustering, registration ordering, uncertainty reasons.
- `tools/ocr_train/split_character_dataset.py` — deterministic passage-safe train/validation/test split.
- `tools/ocr_train/augment_character_dataset.py` — bounded deterministic CCTV-style image/bbox augmentation.
- `tools/ocr_train/check_character_model.py` — ONNX input/output/class-map contract validation.
- `tools/ocr_train/benchmark_character_ocr.py` — identical-crop Sequence OCR vs character OCR benchmark.
- `tools/ocr_train/test_character_dataset.py`
- `tools/ocr_train/test_character_annotations.py`
- `tools/ocr_train/test_character_geometry.py`
- `tools/ocr_train/test_split_character_dataset.py`
- `tools/ocr_train/test_augment_character_dataset.py`
- `tools/ocr_train/test_check_character_model.py`
- `tools/ocr_train/test_benchmark_character_ocr.py`

### Modified files

- `tools/ocr_train/benchmark_utils.py` — add detailed metrics and percentile helpers while preserving existing `score()` output.
- `docs/SPRINT_STATUS.md` — record Stage B offline tooling status only after verification.
- `docs/TRAIN_OCR.md` — document the separate character dataset and its manual-label gate.

No Rust, migration, Docker, model, or frontend file is modified by the offline experiment unless a later approved Stage C plan requires it.

---

### Task 1: Add verified full-plate manifest export

**Files:**
- Create: `tools/ocr_train/character_dataset.py`
- Test: `tools/ocr_train/test_character_dataset.py`

**Interfaces:**
- `VerifiedCrop` dataclass fields: `plate_read_id: int`, `passage_id: str`, `camera_id: int | None`, `label: str`, `image_variant: str`, `source_filename: str`, `output_filename: str`, `verification: str`, `timestamp: str`, `ocr_model: str | None`.
- `load_verified_crops(db_path: Path, snapshot_dir: Path, limit: int | None = None) -> list[VerifiedCrop]`.
- `export_verified_manifest(db_path: Path, snapshot_dir: Path, output_dir: Path, limit: int | None = None) -> int`.
- Manifest format: JSON Lines at `output_dir/manifest.jsonl`; images at `output_dir/images/`.

- [ ] **Step 1: Write failing tests** for:
  - `is_correct=1` selecting `plate` as label;
  - `is_correct=0` selecting a non-`?` `corrected_plate`;
  - unverified rows, incomplete labels, missing crops, and invalid image bytes being excluded;
  - original and rectified variants retaining the same passage ID;
  - output manifest containing provenance and no equal-width character boxes.

- [ ] **Step 2: Run tests and confirm failure**

```bash
python -m unittest tools.ocr_train.test_character_dataset -v
```

Expected: import/function failures because the module does not exist.

- [ ] **Step 3: Implement the read-only exporter**
  - Open SQLite using a read-only URI.
  - Select `plate_reads.id`, `passage_id`, `camera_id`, `plate`, `corrected_plate`, `is_correct`, `verification_status`, `plate_crop_original`, `plate_crop`, `timestamp`, and `ocr_model`.
  - Require `is_correct IS NOT NULL` and the existing verified/corrected status rule.
  - Use original crop as `native`; use `plate_crop` as `rectified` only when it differs from the original source.
  - Validate image decoding with Pillow and copy bytes without modifying the source.
  - Use deterministic output names containing the read ID, variant, and safe source basename.
  - Write one JSON object per crop, including `passage_id` and verification provenance.
  - Never generate character boxes.

- [ ] **Step 4: Run tests and confirm pass**

```bash
python -m unittest tools.ocr_train.test_character_dataset -v
```

Expected: all manifest tests pass.

- [ ] **Step 5: Commit**

```bash
git add tools/ocr_train/character_dataset.py tools/ocr_train/test_character_dataset.py
git commit -m "feat: export verified character OCR manifest"
```

---

### Task 2: Add reviewed YOLO annotation import and validation

**Files:**
- Create: `tools/ocr_train/character_annotations.py`
- Test: `tools/ocr_train/test_character_annotations.py`

**Interfaces:**
- `CLASS_NAMES: tuple[str, ...]` exactly `("0", ..., "9", "A", ..., "Z")`.
- `CharacterBox` dataclass fields: `class_id: int`, `character: str`, `cx: float`, `cy: float`, `width: float`, `height: float`.
- `parse_yolo_line(line: str) -> CharacterBox`.
- `validate_annotation(boxes: Sequence[CharacterBox], image_width: int, image_height: int) -> list[str]` returning explicit errors.
- `load_reviewed_annotations(annotation_dir: Path, review_csv: Path, manifest: Mapping[str, VerifiedCrop]) -> dict[str, list[CharacterBox]]`.

- [ ] **Step 1: Write failing tests** for:
  - exact 36-class mapping;
  - malformed lines, invalid class IDs, non-normalized coordinates, zero-sized boxes, and out-of-bounds boxes;
  - review rows with `verified=0` being rejected;
  - annotation image names absent from the verified manifest being rejected;
  - valid reviewed labels loading successfully.

- [ ] **Step 2: Run tests and confirm failure**

```bash
python -m unittest tools.ocr_train.test_character_annotations -v
```

- [ ] **Step 3: Implement strict import validation**
  - Require review CSV columns `image,annotation_file,verified,reviewer`.
  - Accept only `verified == "1"`.
  - Require every annotation image to exist in the verified manifest.
  - Parse YOLO normalized `class cx cy width height` values.
  - Reject boxes outside `[0,1]`, non-positive boxes, unknown classes, and malformed rows.
  - Return errors with image and line context; do not silently repair labels.
  - Keep expiry-date/unrelated text unlabeled; do not infer labels from full-plate text.

- [ ] **Step 4: Run tests and confirm pass**

```bash
python -m unittest tools.ocr_train.test_character_annotations -v
```

- [ ] **Step 5: Commit**

```bash
git add tools/ocr_train/character_annotations.py tools/ocr_train/test_character_annotations.py
git commit -m "feat: validate reviewed YOLO character annotations"
```

---

### Task 3: Implement character geometry and uncertainty decoding

**Files:**
- Create: `tools/ocr_train/character_geometry.py`
- Test: `tools/ocr_train/test_character_geometry.py`

**Interfaces:**
- `CharacterPrediction` dataclass: `character: str`, `confidence: float`, `bbox: tuple[float, float, float, float]` in xyxy pixels.
- `DecodeResult` dataclass: `text: str`, `characters: list[CharacterPrediction]`, `uncertain: bool`, `reasons: tuple[str, ...]`.
- `class_aware_nms(predictions: Sequence[CharacterPrediction], iou_threshold: float) -> list[CharacterPrediction]`.
- `cluster_rows(predictions: Sequence[CharacterPrediction]) -> list[list[CharacterPrediction]]`.
- `decode_registration(predictions: Sequence[CharacterPrediction], image_width: int, image_height: int, confidence_threshold: float) -> DecodeResult`.

- [ ] **Step 1: Write failing tests** for:
  - single-line center-X order;
  - two-line row clustering and top-to-bottom order;
  - duplicate same-class overlapping boxes being suppressed;
  - small isolated expiry-like row being excluded from the dominant registration rows;
  - missing/large-gap, duplicate, low-confidence, and ambiguous-row cases returning `uncertain=True`;
  - no syntax-based character fabrication.

- [ ] **Step 2: Run tests and confirm failure**

```bash
python -m unittest tools.ocr_train.test_character_geometry -v
```

- [ ] **Step 3: Implement minimal geometry logic**
  - Validate finite xyxy boxes and clamp only for post-processing calculations.
  - Apply class-aware IoU NMS, retaining the highest confidence box.
  - Cluster rows using center-Y distance relative to median character height.
  - Select dominant registration rows by coherent height/area and horizontal support; do not use Indonesian syntax to invent characters.
  - Sort each selected row by center X and concatenate top-to-bottom.
  - Mark uncertainty for invalid geometry, low confidence, unresolved overlap, large internal gaps, missing dominant rows, or multiple equally plausible row groups.
  - Preserve all reasons for benchmark reporting.

- [ ] **Step 4: Run tests and confirm pass**

```bash
python -m unittest tools.ocr_train.test_character_geometry -v
```

- [ ] **Step 5: Commit**

```bash
git add tools/ocr_train/character_geometry.py tools/ocr_train/test_character_geometry.py
git commit -m "feat: decode YOLO character geometry conservatively"
```

---

### Task 4: Add passage-safe split and bbox-aware augmentation

**Files:**
- Create: `tools/ocr_train/split_character_dataset.py`
- Create: `tools/ocr_train/augment_character_dataset.py`
- Test: `tools/ocr_train/test_split_character_dataset.py`
- Test: `tools/ocr_train/test_augment_character_dataset.py`

**Interfaces:**
- `split_by_passage(rows: Sequence[Mapping[str, object]], seed: int, fractions: tuple[float, float, float]) -> dict[str, list[Mapping[str, object]]]`.
- `assert_no_group_overlap(splits: Mapping[str, Sequence[Mapping[str, object]]], group_key: str = "passage_id") -> None`.
- `augment_sample(image: np.ndarray, boxes: Sequence[CharacterBox], rng: random.Random) -> tuple[np.ndarray, list[CharacterBox]]`.

- [ ] **Step 1: Write failing tests** for:
  - deterministic 70/15/15 passage grouping with a seed;
  - no passage appearing in more than one split;
  - all image variants of one passage staying together;
  - transformed boxes remaining normalized and in bounds;
  - disabled augmentation preserving pixels and boxes;
  - perspective/rotation/occlusion transforms not losing box/image correspondence.

- [ ] **Step 2: Run tests and confirm failure**

```bash
python -m unittest tools.ocr_train.test_split_character_dataset tools.ocr_train.test_augment_character_dataset -v
```

- [ ] **Step 3: Implement deterministic splitting**
  - Group rows by `passage_id`.
  - Shuffle groups with `random.Random(seed)`.
  - Assign groups toward 70/15/15 target counts and report actual counts.
  - Optionally produce an identity-disjoint test split by grouping on normalized plate identity.
  - Write `train.jsonl`, `val.jsonl`, `test.jsonl`, and `split_report.json`.

- [ ] **Step 4: Implement bounded realistic augmentation**
  - Use existing OpenCV/NumPy/Pillow dependencies only.
  - Apply at most one blur/de-focus operation, one brightness/contrast operation, one compression operation, and one geometry/occlusion operation per generated sample.
  - Transform boxes with the same affine/perspective matrix.
  - Discard samples when a labeled character becomes less than 25% visible or a box becomes invalid.
  - Record augmentation seed and operation list in the generated manifest.
  - Do not use unrealistic elastic deformation or synthetic labels as a replacement for field samples.

- [ ] **Step 5: Run tests and confirm pass**

```bash
python -m unittest tools.ocr_train.test_split_character_dataset tools.ocr_train.test_augment_character_dataset -v
```

- [ ] **Step 6: Commit**

```bash
git add tools/ocr_train/split_character_dataset.py tools/ocr_train/augment_character_dataset.py tools/ocr_train/test_split_character_dataset.py tools/ocr_train/test_augment_character_dataset.py
git commit -m "feat: split and augment character dataset safely"
```

---

### Task 5: Add ONNX character-model contract validation

**Files:**
- Create: `tools/ocr_train/check_character_model.py`
- Test: `tools/ocr_train/test_check_character_model.py`

**Interfaces:**
- `inspect_model(path: Path) -> dict[str, object]`.
- `validate_contract(metadata: Mapping[str, object]) -> list[str]`.
- CLI: `python tools/ocr_train/check_character_model.py MODEL --manifest MODEL_MANIFEST.json`.

- [ ] **Step 1: Write failing tests** with mocked metadata for:
  - valid `[1,3,H,W]` input and `[1,N,6]` output;
  - wrong channel count, dynamic/unknown dimensions, wrong output rank, wrong output width, and non-float input;
  - missing 36-class map or wrong class order;
  - manifest hash mismatch.

- [ ] **Step 2: Run tests and confirm failure**

```bash
python -m unittest tools.ocr_train.test_check_character_model -v
```

- [ ] **Step 3: Implement validator**
  - Load ONNX Runtime metadata without running production code.
  - Require one input with 3 channels and fixed positive H/W.
  - Require one output with `[1,N,6]` semantics or fail with an explicit export-contract message.
  - Validate the manifest class map, preprocessing, NMS, framework commit, license references, and SHA-256.
  - Print all problems and exit non-zero on any violation.
  - Never install, copy, or activate a model.

- [ ] **Step 4: Run tests and confirm pass**

```bash
python -m unittest tools.ocr_train.test_check_character_model -v
```

- [ ] **Step 5: Commit**

```bash
git add tools/ocr_train/check_character_model.py tools/ocr_train/test_check_character_model.py
git commit -m "feat: validate character ONNX model contract"
```

---

### Task 6: Add offline character benchmark

**Files:**
- Create: `tools/ocr_train/benchmark_character_ocr.py`
- Test: `tools/ocr_train/test_benchmark_character_ocr.py`
- Modify: `tools/ocr_train/benchmark_utils.py`

**Interfaces:**
- `percentile(values: Sequence[float], p: float) -> float`.
- `score_detailed(rows: Sequence[Mapping[str, object]]) -> dict[str, object]`.
- CLI:

```bash
python tools/ocr_train/benchmark_character_ocr.py \
  --manifest split/test.jsonl \
  --sequence-model backend/models/rec_plat.onnx \
  --character-model /path/plate_character_detector.onnx \
  --out character-benchmark.json
```

- [ ] **Step 1: Write failing tests** for:
  - exact accuracy and CER;
  - empty and uncertain rates;
  - false-confident read counting;
  - coverage and p50/p95 latency;
  - condition/camera slice aggregation;
  - failed inference appearing in the report.

- [ ] **Step 2: Run tests and confirm failure**

```bash
python -m unittest tools.ocr_train.test_benchmark_character_ocr -v
```

- [ ] **Step 3: Extend benchmark utilities compatibly**
  - Keep the existing `score()` keys unchanged.
  - Add percentile and detailed metrics as new functions.
  - Use Levenshtein CER, not positional zip accuracy.
  - Treat `empty`, `uncertain`, `failed`, and `wrong_confident` as explicit mutually reported outcomes.

- [ ] **Step 4: Implement benchmark runner**
  - Load one manifest row at a time and pass the same image variant to both engines.
  - Reuse the existing Sequence OCR preprocessing/decoder from `benchmark_ocr_candidates.py`.
  - Decode character detections through `character_geometry.decode_registration`.
  - Record raw outputs, engine-specific confidence, uncertainty reasons, latency, and exception text.
  - Aggregate overall and condition/camera slices.
  - Measure wall-clock and process CPU time for each method. Record peak RSS when `psutil` is installed; otherwise record `resource`-based RSS where supported and set the field to `null` with an explicit availability note.
  - Fail loudly if a model is missing or the manifest is empty; do not fabricate results.
  - Write JSON containing sample counts, metrics, slices, resource measurements, and full failure rows.

- [ ] **Step 5: Run tests and confirm pass**

```bash
python -m unittest tools.ocr_train.test_benchmark_utils tools.ocr_train.test_benchmark_character_ocr -v
```

- [ ] **Step 6: Commit**

```bash
git add tools/ocr_train/benchmark_utils.py tools/ocr_train/benchmark_character_ocr.py tools/ocr_train/test_benchmark_character_ocr.py
git commit -m "feat: benchmark sequence and character OCR"
```

---

### Task 7: Add training/export instructions and document the experiment gate

**Files:**
- Modify: `docs/TRAIN_OCR.md`
- Modify: `docs/SPRINT_STATUS.md`
- Create: `tools/ocr_train/CHARACTER_MODEL_MANIFEST.example.json`
- Test: `tools/ocr_train/test_character_model_manifest.py`

**Interfaces:**
- The example manifest must contain concrete keys: `model_version`, `sha256`, `framework`, `repository_commit`, `weights_source`, `license_sources`, `class_map`, `input`, `preprocessing`, `output`, `nms`, and `dataset_manifest`.

- [ ] **Step 1: Write the failing manifest test** that requires every listed key and exactly 36 ordered classes in `CHARACTER_MODEL_MANIFEST.example.json`.

- [ ] **Step 2: Run the documentation check and confirm failure**

```bash
python -m unittest tools.ocr_train.test_character_model_manifest -v
```

Expected: the manifest file is absent.

- [ ] **Step 3: Add the manifest example and documentation**
  - Document YOLOX-Nano as the first candidate and YOLOX-Tiny as fallback.
  - Document Apache-2.0 source reference and separate weight/data license review.
  - Document external annotation review and the prohibition on equal-width final labels.
  - Document the exact export/check/benchmark commands.
  - State that no model is production-ready until benchmark approval.
  - Update Sprint status to show Stage B offline tooling in progress or complete only after all earlier task tests pass.

- [ ] **Step 4: Run the documentation check and confirm pass**

```bash
python -m unittest tools.ocr_train.test_character_model_manifest -v
```

- [ ] **Step 5: Commit**

```bash
git add docs/TRAIN_OCR.md docs/SPRINT_STATUS.md tools/ocr_train/CHARACTER_MODEL_MANIFEST.example.json tools/ocr_train/test_character_model_manifest.py
git commit -m "docs: define character model training gate"
```

---

### Task 8: Full verification and Stage B decision report

**Files:**
- Create: `docs/SPRINT2_YOLO_CHARACTER_OCR_RESULT.md`

- [ ] **Step 1: Run all Python tests**

```bash
python -m unittest \
  tools.ocr_train.test_benchmark_utils \
  tools.ocr_train.test_character_dataset \
  tools.ocr_train.test_character_annotations \
  tools.ocr_train.test_character_geometry \
  tools.ocr_train.test_split_character_dataset \
  tools.ocr_train.test_augment_character_dataset \
  tools.ocr_train.test_check_character_model \
  tools.ocr_train.test_character_model_manifest \
  tools.ocr_train.test_benchmark_character_ocr -v
```

- [ ] **Step 2: Run repository hygiene checks**

```bash
git diff --check
python -m compileall -q tools/ocr_train
```

- [ ] **Step 3: Run the existing Rust regression suite without changing Rust code**

```bash
docker run --rm tilapia-backend-builder cargo test --bin alpr_backend --no-default-features
```

- [ ] **Step 4: Verify no production model/API changes**

```bash
git diff --name-only HEAD~8..HEAD
find backend/models -maxdepth 1 -type f -printf '%f\n' | sort
```

Expected: no `plate_character_detector.onnx` is installed or selected by Docker.

- [ ] **Step 5: Write the decision report**
  - Record tests, manifest counts, split counts, annotation counts, model contract result, benchmark result, and all failures.
  - If no reviewed annotation dataset or model exists, explicitly report Stage B as tooling-complete but experiment-data-blocked; do not invent metrics.
  - State whether Stage C shadow integration is recommended. Default is **not recommended** unless measured benchmark evidence meets the acceptance criteria.

- [ ] **Step 6: Commit**

```bash
git add docs/SPRINT2_YOLO_CHARACTER_OCR_RESULT.md
git commit -m "docs: report YOLO character OCR offline stage"
```

## Execution stop conditions

Stop before any production Rust integration if any of these is true:

- no manually reviewed character annotation set exists;
- model contract validation fails;
- passage leakage is detected;
- benchmark has fabricated or silently skipped samples;
- YOLO character inference is slower than the available offline budget without evidence of accuracy benefit;
- license or weight provenance is incomplete;
- existing production tests fail.

After Task 8, request explicit approval before writing a Stage C shadow-mode plan.
