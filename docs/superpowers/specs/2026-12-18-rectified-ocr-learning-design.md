# Rectified OCR and Per-Character Learning Design

## Goal

Make a validated rectified crop the preferred OCR and notification image while preserving the original crop as immutable evidence, and improve training exports with operator-verified per-character samples.

## Data flow

1. Detect plate and save original crop.
2. Run automatic rectification with a bounded timeout.
3. If geometry succeeds above the configured score, use the rectified bytes for OCR and store a derived rectified file; otherwise use the original crop.
4. Persist both original and rectified filenames plus rectification method/score/points.
5. Notifications use the preferred rectified file and include the original as optional context when the action supports attachments; original remains the fallback.
6. Dataset export uses the preferred crop for full-plate samples and emits per-character crops only from operator-verified labels without `?`.

## Safety

- Original crop and snapshot are never overwritten.
- Rectification failure falls back to original without dropping the event.
- A low score never silently replaces evidence.
- Operator verification/correction remains the only training truth.
- No OCR text is changed automatically by rectification.

## Storage

Add nullable columns to `plate_reads` for `plate_crop_rectified`, `rectify_method`, `rectify_score`, and `rectify_points`. Existing `plate_crop_enhanced` remains the ESRGAN-derived preview for compatibility.

## Per-character export

Add a dataset export path/format containing `read_id`, `character_index`, `label`, `image`, `image_variant`, `camera_id`, `engine`, and `ocr_model`. Use normalized character positions from the verified label and exclude any label containing `?`. The first implementation may generate equal-width character slices from the rectified one-line crop; it must mark these as derived slices and not overwrite the full crop.

## Compatibility

Existing API fields remain. New fields are optional. Existing notification templates continue to work; `${PLATE_CROP}` resolves to the preferred rectified path when available and original otherwise. Existing Gray/ESRGAN previews and manual rectification remain on-demand.

## Performance

Rectification is bounded and cached by source crop. If the sidecar is unavailable or exceeds the timeout, OCR and notification use the original crop. No RTSP frame pipeline or production model is replaced.
