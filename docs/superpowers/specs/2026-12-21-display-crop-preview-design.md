# Display Crop Preview Design

## Goal
Operator melihat crop plat segera setelah detector menemukan plat, lalu kartu yang sama diperbarui saat OCR/voting final selesai.

## Current problem
`plate_tx` hanya dikirim setelah OCR, voting, evidence persistence, dan sebagian processing selesai. Group display therefore cannot show the crop while OCR is still running.

## Design
- Add a display-only broadcast event contract with `preview` and `result` messages.
- The inference worker creates a native crop preview immediately after a bbox is detected, before OCR for the Rust and `fastalpr-ocr` paths.
- Preview events are transient and never enter `plate_reads`, History, webhook, or gate logic.
- The final event carries the same `preview_id`; the group display replaces the processing card instead of adding a second card.
- The preview crop file is reused as the immutable original crop when the final History row is persisted, avoiding a second crop encode.
- Preview creation is deduplicated by camera and overlapping bbox for a short in-memory window, so repeated frames do not flood the display.
- Existing combined FastALPR detection+OCR remains on its existing final event path until it exposes detection-only output.

## Event contract
```json
{"type":"display_preview","preview_id":"...","camera_id":4,"crop_path":"preview-...webp","timestamp":"...","status":"PROCESSING"}
{"type":"display_result","preview_id":"...","id":1423,"plate":"B1234XYZ","confidence":0.94,"detection_status":"CONFIRMED","camera_id":4,"crop_path":"preview-...webp","timestamp":"..."}
```

## UI behavior
- A preview card shows the crop and `Memproses...` while the plate text is unavailable.
- A result event updates that card with plate, confidence, final status, and existing comparison data.
- If preview saving fails, OCR/history behavior continues unchanged.
- Stale processing cards are removed after a short timeout if no result arrives.

## Non-goals
- No change to OCR models, voting thresholds, gate behavior, webhook timing, or History semantics.
- No full-frame preview in the group display.
- No new dependency.

## Verification
- Unit-test bbox preview deduplication and event upsert identity.
- Run all backend Rust tests and frontend production build.
- Deploy backend/frontend and verify `/api/health` returns 200.
