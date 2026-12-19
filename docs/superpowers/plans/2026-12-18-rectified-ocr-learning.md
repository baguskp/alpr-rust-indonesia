# Plan: Rectified OCR and Per-Character Learning

## Scope

1. Add rectification metadata and preferred crop fields to the database/model/API.
2. Add a production helper that rectifies a saved crop with timeout, validation, fallback, and deterministic derived filename.
3. Change the event pipeline to save the original crop, produce rectified crop before OCR persistence, and pass the preferred crop to actions.
4. Update dataset export and cleanup protection for rectified files; add per-character verified export without `?` labels.
5. Update frontend schemas/history/correction views to prefer rectified while retaining original access.
6. Add focused tests for fallback, metadata persistence, notification path selection, and per-character export.
7. Run Python tests, Rust formatting/checks where available, frontend tests/build, and Docker release build.

## Checkpoints

- Checkpoint A: migration/model/helper tests pass; no runtime behavior change yet.
- Checkpoint B: pipeline and notification behavior integrated; inspect diff and run focused tests.
- Checkpoint C: exports/UI integrated; run full available verification.

## Explicitly not included

- Training a new PaddleOCR model.
- Replacing the original evidence file.
- Automatic correction of OCR text from temporal guesses.
- Creating separate production models per camera or image type.
