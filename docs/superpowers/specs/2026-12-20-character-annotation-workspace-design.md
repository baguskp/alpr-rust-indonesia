# VISTA Character Annotation Workspace Design

Date: 2026-12-20
Status: Archived 23 Dec 2026 — **Character OCR** tab hidden from dashboard navigation; backend/data/frontend component retained as archive. Not used by the active ONNX Sequence OCR training path.

## Goal

Bring manual character-box annotation into the existing VISTA web application so operators do
not need a second annotation application. The workspace prepares a reviewed 36-class YOLO
character dataset while preserving production OCR, original evidence, verification history,
and the offline-only experiment gate.

## Scope

### In scope

- Admin-only character annotation workspace in the existing frontend.
- Queue sourced from operator-verified complete History records.
- Rectified crop preferred; native crop used when rectified is unavailable.
- Equal-width boxes shown only as editable proposals.
- Draft, verified, and rejected annotation states.
- Immutable verified annotation versions.
- Server-side validation and reviewed-label export for offline training/benchmarking.
- Tests for migration, API validation, coordinate handling, and the editor's core behavior.

### Out of scope

- Character OCR inference in Rust production.
- Automatic model training, model promotion, or model selection.
- Changes to Sequence OCR, FastALPR, tracking, voting, gate, webhook, correction memory, or
  History records.
- Frontend redesign outside the new annotation workspace.
- Treating equal-width segmentation or OCR confidence as ground truth.

## User and data flow

1. An admin opens **Character OCR** in the existing VISTA frontend.
2. The queue selects History rows whose operator verification is `VERIFIED` or `CORRECTED`,
   whose normalized label is complete, and whose canonical crop exists.
3. The canonical image is `plate_crop` when present (rectified); otherwise it is
   `plate_crop_original` (native). The original source remains immutable.
4. The API returns the crop, label, provenance, existing annotation version, and an editable
   equal-width proposal. Proposal boxes are explicitly marked `reviewed=false`.
5. The admin moves/resizes boxes, changes classes, adds/deletes boxes, and marks boxes reviewed.
   Expiry dates and unrelated text are ignored unless the admin deliberately creates an invalid
   annotation; they are not inferred from the full-plate label.
6. Draft changes can be saved and resumed. `Verifikasi & Lanjut` performs server validation,
   locks the version, and advances to the next queue item.
7. Reopening a verified item creates a new draft version that supersedes the old version; the
   old verified record remains immutable.
8. An admin downloads a reviewed dataset package. Training and benchmark scripts consume that
   package offline; no web action activates a model.

## Persistence

Add an additive migration creating `character_annotation_sets`:

- `id INTEGER PRIMARY KEY`
- `plate_read_id INTEGER NOT NULL`
- `image_variant TEXT NOT NULL` (`rectified` or `native`)
- `source_filename TEXT NOT NULL`
- `source_sha256 TEXT NOT NULL`
- `version INTEGER NOT NULL`
- `status TEXT NOT NULL` (`DRAFT`, `VERIFIED`, `REJECTED`)
- `rejection_reason TEXT NULL`
- `boxes_json TEXT NOT NULL` — array of `{class_id, character, cx, cy, width, height,
  reviewed, source}`
- `reviewer_id INTEGER NULL`
- `supersedes_id INTEGER NULL`
- `created_at TEXT NOT NULL`
- `updated_at TEXT NOT NULL`
- `verified_at TEXT NULL`

Add a uniqueness constraint on `(plate_read_id, image_variant, version)` and an index on
`(status, updated_at)`. The latest version is the row with the greatest version for a
`plate_read_id` and `image_variant`. No foreign-key cascade may delete evidence or History
records.

Draft rows are mutable. A verified row is immutable. Reopening creates `version + 1` with
`supersedes_id` pointing to the verified row. The source SHA-256 is checked whenever an
annotation is loaded or finalized, preventing silent annotation of changed evidence.

## API

All routes use the existing admin authentication middleware and return explicit validation
errors. No route modifies `plate_reads`.

- `GET /api/character-annotations/queue`
  - Filters: `status`, `camera_id`, `from`, `to`, `page`, `per_page`.
  - Returns canonical crop metadata, label, annotation status, reviewer, and version.
- `GET /api/character-annotations/{plate_read_id}`
  - Returns the canonical crop, immutable provenance, current annotation, and proposal boxes.
- `PUT /api/character-annotations/{plate_read_id}`
  - Saves a draft for the expected version. Uses optimistic version checking. It cannot mutate
    a `VERIFIED` row.
- `POST /api/character-annotations/{plate_read_id}/reopen`
  - Creates the next draft version from the latest verified version.
- `POST /api/character-annotations/{plate_read_id}/verify`
  - Validates and locks the current draft as `VERIFIED`.
- `POST /api/character-annotations/{plate_read_id}/reject`
  - Records `REJECTED` with reviewer and reason; it does not delete the source crop.
- `GET /api/character-annotations/export`
  - Admin-only download of a ZIP containing canonical images, YOLO labels, JSONL provenance,
    class map, and a review report. Only `VERIFIED` latest versions are included.

Draft saves require valid finite normalized boxes but may be incomplete. Final verification
requires all of the following:

- exact class map `0-9,A-Z`;
- every box has positive size and remains inside `[0,1]` bounds;
- every box has `reviewed=true`;
- the number and geometry-ordered text of boxes match the operator-verified label;
- the source file and SHA-256 match the immutable crop provenance;
- no duplicate version or stale optimistic-concurrency version is accepted.

The server reports errors with box indexes and never silently repairs coordinates or labels.

## Frontend workspace

Add a top-level **Character OCR** tab visible only to admins. Keep existing History and
verification flows unchanged.

### Queue panel

- Pending/Draft/Verified/Rejected filters.
- Camera/date filters and progress counts.
- One queue item per `plate_read` canonical crop, not one item per native/rectified variant.
- Shows label, verification source, crop variant, and annotation status.

### Editor panel

- Crop displayed at its natural aspect ratio with a coordinate overlay.
- Proposal boxes are visibly labeled as provisional.
- Drag to create a box, drag handles to resize, click a box to change its class, delete key to
  remove, and keyboard shortcuts for the 36-class picker.
- Each box has a reviewed toggle. A global `Konfirmasi semua box` action is allowed only after
  the admin has visibly reviewed the current image; it still leaves the server as final gate.
- Buttons: `Simpan Draft`, `Verifikasi & Lanjut`, `Reject`, and `Lewati`.
- Save errors preserve the local draft and explain the invalid box or stale version.
- The editor never writes equal-width proposals as verified automatically.

Coordinate conversion is centralized in a small frontend utility and tested independently:
canvas pixels map to normalized `[0,1]` boxes, and normalized boxes render back without drift.

## Export and offline boundary

The export package is the handoff between the single VISTA operator application and the
offline experiment tools. It contains no production model and cannot change runtime settings.
The existing Python annotation validator and benchmark can consume the package after a small
manifest adapter if needed. The web application must not start training, install a model, or
update correction memory from an annotation action.

## Error handling and safety

- Missing or invalid source crops leave the item out of the queue and expose a diagnostic
  reason; they are not replaced with generated evidence.
- A deleted/changed source crop causes finalization to fail with a provenance error.
- Concurrent admin edits return a conflict and require reload; last-write-wins is forbidden.
- Rejected items remain auditable and can be reopened as a new draft.
- All admin mutations are logged with user ID and timestamp where the existing audit pattern
  permits; no production History event is emitted for annotation edits.

## Verification plan

Before implementation is considered complete:

1. Rust tests cover migration-backed insert/load, admin authorization, canonical-crop
   selection, normalized-box validation, version immutability, stale-version conflicts, and
   verified-only export.
2. Frontend tests cover proposal rendering, box drag/resize conversion, class editing,
   reviewed-state gating, and draft/verify error handling.
3. Run the existing Rust regression suite and frontend test/build suite.
4. Export a small real admin-reviewed sample and run the offline annotation validator.
5. Confirm no Rust production OCR path, model directory, History row, gate, webhook, or API
   compatibility outside the new admin endpoints changed.

The first implementation slice should deliver migration + API + frontend queue/editor with
no training integration. Benchmarking and any Stage C shadow work remain separate approval
steps.
