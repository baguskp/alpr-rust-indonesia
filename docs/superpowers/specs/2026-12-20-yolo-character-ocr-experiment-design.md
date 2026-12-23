# VISTA Hybrid OCR & YOLO Character Recognition

## Status

Archived 23 Dec 2026: the **Character OCR** tab is hidden from dashboard navigation and this experiment is not used by the active ONNX Sequence OCR training path. Backend/data/offline tooling is retained as archive.

Stage A feasibility is complete. This design covers Stage B offline experiment only.
It does not enable shadow mode, adaptive hybrid recognition, or production model replacement.

## Goals

- Train and evaluate a separate 36-class character detector for Indonesian plate crops.
- Reuse operator-verified VISTA plate images without treating OCR output as ground truth.
- Produce a validated ONNX artifact and reproducible benchmark against existing Sequence OCR.
- Preserve the existing Rust/ONNX plate detector, PaddleOCR, FastALPR, tracking, voting,
  correction memory, verification, and API compatibility.

## Non-goals

- Replacing the production plate detector or Sequence OCR.
- Running YOLO character inference in production or shadow mode.
- Automatic character annotation from equal-width segmentation.
- Automatic training, model promotion, correction-memory updates, or business actions.
- Building a new annotation application.
- Adding frontend UI beyond existing dataset/model workflows.

## Current boundaries

The production recognition boundary is `PlateCandidate` in `backend/src/lpr/pipeline.rs`.
PaddleOCR is implemented concretely in `backend/src/lpr/recognition.rs`; FastALPR is an
HTTP adapter in `backend/src/lpr/fastalpr.rs`. There is no shared recognition trait.
The plate detector in `backend/src/lpr/detection.rs` assumes a plate-only class and an
end-to-end `[1,N,6]` output, so the character model must use a separate detector wrapper.

`system.rs` has one blocking inference worker shared by cameras. Stage B remains offline;
future shadow execution must use a bounded separate worker and must not run in this worker
without an explicit resource gate.

## Model selection

The first candidate is YOLOX-Nano because the official repository is Apache-2.0 and
provides an ONNX Runtime deployment path. YOLOX-Tiny is the fallback if Nano recall is
insufficient. PP-YOLOE/PicoDet and RT-DETR remain alternatives, but their training or
runtime cost is less attractive for the first CPU-oriented experiment. Ultralytics models
are not the default choice because the current official source license is AGPL-3.0;
using them for internal production would require legal review or an applicable commercial
license. Source, pretrained-weight, and dataset licenses must all be recorded separately.

## Data contract

The character model uses exactly 36 classes in this order:

```text
0 1 2 3 4 5 6 7 8 9 A B C D E F G H I J K L M N O P Q R S T U V W X Y Z
```

The sequence OCR dictionary order is not reused because it is currently `A-Z,0-9`.

The normalized model contract is:

```text
input:  [1, 3, H, W] float32 RGB, letterboxed, values / 255
output: [1, N, 6] float32 xyxy, confidence, class_id
```

The final fixed input dimensions are selected during the pilot benchmark. The initial
candidate is a wide plate-crop shape rather than the existing square plate-detector shape.
The export validator must record the actual input shape and reject an incompatible model.

Every artifact must include a manifest containing:

- model version and SHA-256;
- framework and repository commit;
- source weights and dataset provenance;
- license references for code, weights, and data;
- class map;
- input shape and preprocessing;
- output contract;
- NMS configuration;
- export tool versions.

## Dataset workflow

1. Export only operator-verified full-plate labels from VISTA.
2. Preserve passage ID, camera ID, image variant, verification provenance, and source file.
3. Keep native and rectified crops as separate variants tied to the same passage.
4. Generate character boxes only as candidate proposals.
5. Review boxes manually in an external annotation tool.
6. Label registration characters only; expiry-date and unrelated text must not be labels.
7. Mark ambiguous, occluded, or unreadable characters as excluded/uncertain.
8. Export YOLO labels only from manually validated annotations.
9. Split by passage, not image. Keep all consecutive frames and crop variants together.
10. Prepare an optional identity-disjoint test set using plate identities absent from training.

The existing equal-width builder is not an annotation source for final training labels.
It may only remain as an explicitly provisional proposal tool if its output is marked
unverified and cannot enter the training manifest.

## Dataset augmentation

Apply moderate, bbox-aware augmentations representing SMT CCTV:

- motion blur and defocus;
- brightness/contrast, shadow, and glare;
- JPEG/compression artifacts;
- perspective and small rotation;
- dirt and partial occlusion;
- black, white, and yellow plates;
- truck plates and non-standard spacing.

Samples with insufficient character visibility are discarded or flagged. Synthetic data
may supplement real samples but cannot replace the verified field crop set.

## Experiment implementation

Stage B adds offline tooling first:

- verified manifest exporter/validator;
- external-annotation import validator;
- YOLO split-by-passage validator;
- augmentation/export tool;
- ONNX model contract checker;
- character detector offline inference;
- benchmark runner using identical held-out crops.

The existing production Rust path is not changed by the offline experiment. A future Rust
integration may add a narrow internal character result type and convert it to the existing
`PlateCandidate`, but no public API shape is changed in Stage B.

## Post-processing benchmark behavior

The offline decoder must:

1. reject invalid boxes;
2. apply class-aware NMS and duplicate suppression;
3. cluster rows before ordering;
4. sort single-line rows by center X;
5. handle multi-line geometry explicitly;
6. prevent expiry-date/foreign text from entering registration text;
7. preserve per-character confidence and boxes;
8. emit an uncertain result when characters are missing, duplicated, or ambiguous;
9. avoid forcing Indonesian plate syntax when visual evidence is insufficient.

## Benchmark protocol

All compared methods receive the same held-out crop and image variant:

- A: existing Sequence OCR;
- B: YOLO Character OCR;
- C: Sequence OCR on validated rectification;
- D: YOLO Character OCR on validated rectification;
- E: hybrid is reserved for a later stage and is not enabled by Stage B.

Record, including zero-result and failed samples:

- exact plate accuracy;
- character error rate;
- empty recognition rate;
- uncertain recognition rate;
- false confident read rate;
- accepted-read coverage;
- p50/p95 inference and end-to-end latency;
- CPU/RAM/GPU usage where available;
- day/night, blur, glare, dirt, small crop, perspective, background, truck, and camera slices.

Confidence values from different engines are not compared directly without calibration.
Every skipped/failed sample must appear in the benchmark failure report.

## Future shadow boundary

Shadow deployment is a separate Stage C gate. Its planned record can reuse
`plate_model_opinions` with additive metadata for model version, source frame ID, image
variant, inference duration, character predictions, and boxes. Shadow results must not:

- change the production `plate_reads` result;
- create an independent frame vote;
- update correction memory or verified labels;
- trigger gate or webhook actions.

The source frame ID should be internal runtime metadata, not a public API change.

## Configuration policy

Future configuration defaults:

```env
YOLO_CHAR_ENABLED=false
YOLO_CHAR_MODEL=models/plate_character_detector.onnx
YOLO_CHAR_INPUT_SIZE=640 # long-side target; exported HxW is recorded in the manifest
YOLO_CHAR_CONF_THRESHOLD=0.50
YOLO_CHAR_SHADOW_MODE=true
OCR_HYBRID_ENABLED=false
OCR_HYBRID_MODE=adaptive
```

Stage B tooling may accept these names, but the production service must not require the
experimental model to start. Missing model behavior must be tested before Stage C.

## Test plan

- Existing production OCR works with experimental mode disabled.
- Missing experimental model does not block startup.
- Single-line and multi-line ordering are deterministic.
- Expiry-date characters are excluded by fixtures.
- Missing/duplicate characters become uncertain.
- Annotation validator rejects unverified character boxes.
- Passage split prevents related-frame leakage.
- ONNX input/output/class mapping is validated.
- Benchmark includes failures and zero-result samples.
- No production model or database label is modified by offline tooling.

## Acceptance criteria for Stage B

Stage B is complete only when:

1. A manually reviewed YOLO character dataset exists with provenance.
2. Train/validation/test counts and distributions are reported.
3. No passage leakage exists between splits.
4. A versioned ONNX model passes the contract validator.
5. Offline inference handles single-line, multi-line, missing, duplicate, and expiry-text fixtures.
6. The benchmark compares the agreed methods on identical held-out samples.
7. Accuracy, CER, uncertainty, coverage, latency, resource use, and failure counts are reported.
8. No production model, correction memory, operator label, history result, gate, or webhook is changed.
9. Stage C is explicitly approved based on benchmark evidence.

## Risks and mitigations

- **No verified character boxes:** use manual external annotation and block training export
  until validation is complete.
- **Expiry-date false positives:** include hard-negative samples and geometry tests.
- **Confidence mismatch:** calibrate per engine; never select by raw confidence alone.
- **CPU contention:** keep Stage B offline and require a bounded worker before Stage C.
- **ONNX export mismatch:** validate input/output/class map before any Rust integration.
- **License uncertainty:** record licenses for framework, weights, and datasets in the manifest.
- **Dataset leakage:** split by passage and optionally by plate identity.

## Decision gate

After Stage B benchmark results, stop and request approval. Do not implement adaptive hybrid
arbitration or enable any experimental model in production without that approval.
