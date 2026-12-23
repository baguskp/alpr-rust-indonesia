# Stage B YOLO Character OCR Result

Date: 2026-12-20

> **Status 23 Dec 2026 (archived):** The **Character OCR** tab has been hidden from the
dashboard navigation. Backend endpoints, tables, and frontend components are retained for
archive/export compatibility; the experiment remains offline-only and is not connected to
the active ONNX Sequence OCR training path. Archive data: 22 VERIFIED crops (156 boxes,
26/36 classes), 13 DRAFT records, last activity 21 Dec 2026.

## Decision

**Stage B offline tooling is complete; the experiment is data-blocked.** Stage C shadow
integration is **not recommended or approved**.

No manually reviewed character-box dataset, experimental character ONNX model, or labeled
replay/field benchmark is available. Therefore this report makes no accuracy, coverage, or
latency claim and does not recommend a production model.

## Delivered tooling

- Verified native/rectified crop manifest export with immutable evidence provenance.
- Strict reviewed YOLO annotation import for the ordered 36-class `0-9,A-Z` map.
- Class-aware NMS, row clustering, conservative ordering, and explicit uncertainty reasons.
- Passage-safe deterministic splitting and bbox-aware bounded augmentation.
- ONNX input/output, class-map, provenance, preprocessing, NMS, and SHA-256 contract checks.
- Same-crop Sequence OCR vs character OCR benchmark with CER, exact accuracy, coverage,
  uncertainty, false-confident reads, failures, slices, latency, and resource fields.
- Training/export gate documentation and an example model manifest.
- Integrated admin-only Character OCR web workspace with draft/versioned review and export
  (now hidden from dashboard navigation; retained as archive).

## Verification evidence

| Check | Result |
|---|---|
| Stage B Python tests | **35 passed** |
| Python compileall | passed |
| `git diff --check` | passed |
| Rust regression (`cargo test --bin alpr_backend --no-default-features`) | **84 passed** |
| Character model contract against real model | not run; no experimental model exists |
| Character annotation web workspace | implemented; frontend build passed; awaiting admin-reviewed boxes |
| Comparative labeled benchmark | not run; no reviewed dataset/model exists |
| Installed character model | none |
| Production API/Rust/model changes from Stage B | none |

Production model directory still contains only the existing plate/Sequence OCR artifacts; no
`plate_character_detector.onnx` was added or selected.

## Current data snapshot

The live read-only export was run from the backend volumes into a temporary offline pack
(not committed to the repository): **1,140 verified crop variants**, **834 passages**, and
**263 normalized plate labels**. It contains 305 native and 835 rectified variants. The
passage-safe split produced 797 train, 171 validation, and 172 test rows.

Character annotation status is still **0 verified boxes**; an `annotation_review.csv` queue
with 1,140 rows was prepared, but no equal-width or automatically inferred boxes were
accepted as labels.

## Blocking items

1. Build a manually reviewed character-box dataset from operator-verified crops. Full-plate
   verification is insufficient; equal-width boxes may only be annotation proposals.
2. Train/export an external 36-class model with pinned source, weights, dataset, license, and
   SHA-256 provenance.
3. Run contract validation and the comparative labeled benchmark on passage-safe splits.
4. Review false-confident reads, uncertainty behavior, CPU/RSS/latency, and camera/condition
   slices against the acceptance criteria before requesting approval.

Original evidence and historical data remain immutable. The existing production Sequence OCR,
tracking, voting, verification, correction memory, actions, gate, webhook behavior, and APIs
remain unchanged by Stage B. Explicit approval is required before any Stage C shadow-mode plan.

## Working-tree note

The repository still has pre-existing uncommitted webhook changes in `README.md` and backend
Rust files. They are outside this Stage B change set and were not modified by the offline
experiment tooling.
