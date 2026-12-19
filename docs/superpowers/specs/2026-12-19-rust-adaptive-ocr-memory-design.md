# Rust Adaptive OCR Memory Design

## Goal
Improve OCR results using only operator-confirmed corrections, shared globally across TS1, TS2, and TS3, without retraining ONNX weights or replacing original evidence crops.

## Scope
- Store verified operator mappings from OCR output to canonical plate.
- Aggregate mappings across all cameras.
- Apply a conservative exact/fuzzy adaptive correction during Rust recognition.
- Keep automatic OCR as the primary source when adaptive evidence is weak or conflicting.
- Add unit tests for eligibility, global camera behavior, thresholds, and conflict handling.

## Non-goals
- Online neural-network retraining.
- Learning from unverified or uncertain records.
- Camera-specific plate identity restrictions.
- Replacing original crops or changing transaction deduplication.

## Data flow
1. Operator verifies or corrects a history record.
2. Backend records the final canonical plate already used by the verification flow.
3. Rust upserts an adaptive memory row only when the final label is complete and trusted.
4. New OCR output queries adaptive memory using normalized OCR text.
5. A sufficiently supported exact/fuzzy match becomes an additional candidate and may replace the OCR text only when it is unambiguous and above threshold.
6. Conflicting or weak matches leave the OCR result unchanged.

## Persistence
Add a SQLite table containing:
- normalized OCR text;
- canonical verified plate;
- confirmation count;
- last confirmation timestamp;
- optional last confidence metadata.

The key is global and must not include `camera_id`, so the same plate can be learned from TS1, TS2, or TS3.

## Safety rules
- Exclude labels containing `?`.
- Exclude empty or malformed labels.
- Require at least two independent operator confirmations before automatic application.
- Prefer exact OCR mappings; use limited edit-distance matching only when there is one clear winner.
- Never apply a mapping when two candidates have comparable support.
- Preserve raw OCR and original crop for auditability.

## Code areas
- New migration under `backend/migrations/`.
- Small adaptive-memory module under `backend/src/lpr/`.
- Verification handler integration in `backend/src/handlers/plates.rs` or the existing DB service, preserving current audit behavior.
- Recognition integration at the shared post-OCR normalization point in `backend/src/lpr/recognition.rs` or `system.rs`.
- Unit tests beside the adaptive-memory module and existing recognition tests.

## Verification
- Run focused Rust tests for the new module first.
- Run the backend test suite/build.
- Rebuild the backend container and check health.
- Confirm records from different camera IDs contribute to one global mapping.
- Confirm unverified and uncertain records do not affect adaptive memory.
