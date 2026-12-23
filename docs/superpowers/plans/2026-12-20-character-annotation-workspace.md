# Character Annotation Workspace Implementation Plan

> **Status 23 Dec 2026 (archived):** The **Character OCR** tab is hidden from dashboard navigation; backend/data/frontend component are retained as archive. This plan is historical and not part of the active ONNX Sequence OCR training path.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add an admin-only character-box annotation workspace to the existing VISTA web app, with immutable reviewed versions and a verified-only offline export, without changing production OCR behavior.

**Architecture:** Add a small Rust domain module for class-map, geometry, canonical-crop, proposal, version, and validation rules; expose those rules through an admin-only Axum handler backed by an additive SQLite migration. Add a frontend tab with a queue and an HTML image overlay editor, using normalized boxes and direct Axios calls; no new runtime dependency and no model inference in the web app.

**Tech Stack:** Rust/Axum, SQLx/SQLite migrations, existing `image`, `sha2`, and `ZipStore` utilities, React 19, TypeScript, existing shadcn/Tailwind components, Axios, and Node's existing `node:test` utility-test pattern.

**Spec:** `docs/superpowers/specs/2026-12-20-character-annotation-workspace-design.md`

## Global Constraints

- Only admins may access character annotation routes or the Character OCR tab.
- Queue only operator-verified complete labels with an available canonical crop.
- Prefer `plate_crop` as rectified and fall back to `plate_crop_original` as native.
- Equal-width boxes are proposals only and are never final ground truth without review.
- Original evidence and `plate_reads` remain immutable; annotation edits use separate versioned rows.
- A `VERIFIED` annotation version is immutable; reopening creates a new draft version.
- Final verification requires finite normalized boxes, valid class IDs, reviewed boxes, and geometry-ordered text equal to the operator label.
- No Rust production OCR, model selection, training activation, gate, webhook, correction-memory, or History behavior changes.
- Existing dependencies and UI patterns must be reused; do not add a canvas or annotation dependency.
- Every task ends with focused tests and a separate commit.

---

## File Map

### Backend

- `backend/migrations/20261220110000_create_character_annotation_sets.sql` — additive annotation/version table and indexes.
- `backend/src/character_annotations.rs` — 36-class constants, serialized box types, canonical-crop selection, proposal generation, SHA-256 helpers, and validation/version rules with unit tests.
- `backend/src/handlers/character_annotations.rs` — admin queue, detail, draft, reopen, verify, reject, and ZIP export handlers with integration-style SQLite tests where practical.
- `backend/src/main.rs` — register the new domain module.
- `backend/src/handlers/mod.rs` — export the new handlers.
- `backend/src/router.rs` — register admin-only routes.

### Frontend

- `frontend/lib/character-annotations.ts` — typed Axios API functions and response/payload types.
- `frontend/lib/character-annotation-utils.ts` — normalized/pixel coordinate conversion, proposal rendering helpers, and local box validation.
- `frontend/lib/character-annotation-utils.test.ts` — pure coordinate and validation tests using the existing `node:test` pattern.
- `frontend/src/components/CharacterAnnotationWorkspace.tsx` — admin queue, editor overlay, class picker, draft/verify/reject controls, and export button.
- `frontend/src/App.tsx` — add the admin-only Character OCR tab and content.

---

### Task 1: Add the annotation domain and additive migration

**Files:**
- Create: `backend/migrations/20261220110000_create_character_annotation_sets.sql`
- Create: `backend/src/character_annotations.rs`
- Modify: `backend/src/main.rs`
- Test: `backend/src/character_annotations.rs` unit-test module

**Interfaces:**
- `pub const CHARACTER_CLASSES: [&str; 36]` in digits-then-letters order.
- `pub struct CharacterBox { class_id: u8, character: String, cx: f32, cy: f32, width: f32, height: f32, reviewed: bool, source: String }` with serde support.
- `pub struct AnnotationVersion { plate_read_id: i64, image_variant: String, source_filename: String, source_sha256: String, version: i64, status: String, boxes: Vec<CharacterBox>, reviewer_id: Option<i64>, rejection_reason: Option<String> }`.
- `pub fn validate_boxes(boxes: &[CharacterBox], label: &str, require_reviewed: bool) -> Result<(), Vec<String>>`.
- `pub fn geometry_text(boxes: &[CharacterBox]) -> String` sorting by center-Y rows and center-X.
- `pub fn canonical_crop(plate_crop: Option<&str>, plate_crop_original: Option<&str>) -> Option<(&str, &'static str)>`.
- `pub fn equal_width_proposal(label: &str) -> Vec<CharacterBox>` returning boxes with `reviewed=false` and `source="proposal"`.
- `pub fn sha256_hex(bytes: &[u8]) -> String`.

- [ ] **Step 1: Write failing Rust tests for the domain rules.**

Add tests for:

```rust
#[test]
fn class_map_is_digits_then_letters() { /* assert 36 exact values */ }

#[test]
fn canonical_crop_prefers_rectified_and_falls_back_to_native() { /* assert variants */ }

#[test]
fn proposal_boxes_are_unreviewed_and_normalized() { /* label B1234CD => 7 boxes */ }

#[test]
fn final_validation_rejects_unreviewed_or_mismatched_boxes() { /* explicit errors */ }

#[test]
fn final_validation_accepts_geometry_order_matching_label() { /* valid boxes pass */ }

#[test]
fn invalid_class_bounds_nan_zero_size_and_out_of_bounds_are_rejected() { /* no repair */ }
```

- [ ] **Step 2: Run the focused test and confirm it fails.**

Run:

```bash
docker run --rm tilapia-backend-builder cargo test character_annotations --no-default-features
```

Expected: compile failure because `character_annotations` does not exist.

- [ ] **Step 3: Create the migration.**

Create `character_annotation_sets` with:

```sql
CREATE TABLE character_annotation_sets (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    plate_read_id INTEGER NOT NULL,
    image_variant TEXT NOT NULL CHECK (image_variant IN ('rectified', 'native')),
    source_filename TEXT NOT NULL,
    source_sha256 TEXT NOT NULL,
    version INTEGER NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('DRAFT', 'VERIFIED', 'REJECTED')),
    rejection_reason TEXT,
    boxes_json TEXT NOT NULL,
    reviewer_id INTEGER,
    supersedes_id INTEGER,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    verified_at TEXT,
    UNIQUE (plate_read_id, image_variant, version)
);
CREATE INDEX idx_character_annotation_sets_status_updated
    ON character_annotation_sets(status, updated_at);
CREATE INDEX idx_character_annotation_sets_plate_variant
    ON character_annotation_sets(plate_read_id, image_variant, version);
```

Do not add cascade behavior that can delete `plate_reads` or snapshot files.

- [ ] **Step 4: Implement the domain module and register it in `main.rs`.**

Use existing `serde`, `sha2`, and `image` dependencies. Reject malformed boxes instead of
clamping or inferring. Implement row clustering with median box height, then center-X ordering,
matching the offline geometry rules. Keep draft validation separate from final validation:
drafts require valid finite boxes but may be incomplete; final versions require reviewed boxes and
`geometry_text(boxes) == normalized_operator_label`.

- [ ] **Step 5: Run the focused tests and migration-aware Rust test.**

Run:

```bash
docker run --rm tilapia-backend-builder cargo test character_annotations --no-default-features
docker run --rm tilapia-backend-builder cargo test --bin alpr_backend --no-default-features
```

Expected: domain tests pass and the existing suite remains green.

- [ ] **Step 6: Commit.**

```bash
git add backend/migrations/20261220110000_create_character_annotation_sets.sql \
  backend/src/character_annotations.rs backend/src/main.rs
git commit -m "feat: add character annotation domain and storage"
```

---

### Task 2: Add admin queue, detail, draft, and version handlers

**Files:**
- Create: `backend/src/handlers/character_annotations.rs`
- Modify: `backend/src/handlers/mod.rs`
- Modify: `backend/src/router.rs`
- Test: `backend/src/handlers/character_annotations.rs` unit/integration tests

**Interfaces:**

Request payloads:

```rust
struct SaveCharacterAnnotationPayload {
    expected_version: i64,
    boxes: Vec<CharacterBox>,
}

struct RejectCharacterAnnotationPayload {
    expected_version: i64,
    reason: String,
}
```

Routes:

```text
GET  /api/character-annotations/queue
GET  /api/character-annotations/{plate_read_id}
PUT  /api/character-annotations/{plate_read_id}
POST /api/character-annotations/{plate_read_id}/reopen
POST /api/character-annotations/{plate_read_id}/verify
POST /api/character-annotations/{plate_read_id}/reject
```

- [ ] **Step 1: Write failing tests for route helpers and persistence behavior.**

Cover:

```rust
#[tokio::test]
async fn queue_only_returns_verified_complete_rows_with_canonical_crop() { /* seed SQLite */ }

#[tokio::test]
async fn non_admin_is_rejected_before_annotation_mutation() { /* 403 */ }

#[tokio::test]
async fn saving_draft_persists_boxes_and_expected_version() { /* DRAFT row */ }

#[tokio::test]
async fn stale_draft_version_returns_conflict() { /* 409 */ }

#[tokio::test]
async fn verified_version_cannot_be_mutated() { /* 409/400 */ }

#[tokio::test]
async fn reopen_creates_next_draft_version_and_preserves_verified_row() { /* version + 1 */ }

#[tokio::test]
async fn verify_requires_reviewed_boxes_matching_label() { /* validation error */ }
```

Use an in-memory SQLite pool with the repository migrations and seed only the required
`users`, `plate_reads`, and snapshot files. Do not update `plate_reads` in any handler test.

- [ ] **Step 2: Run the focused tests and confirm failure.**

Run:

```bash
docker run --rm tilapia-backend-builder cargo test character_annotations --no-default-features
```

Expected: compile failure because the handler module and routes are not defined.

- [ ] **Step 3: Implement admin queue and detail loading.**

The queue query must:

- join only `plate_reads` rows where `is_correct IS NOT NULL` and status is `VERIFIED` or
  `CORRECTED`;
- normalize/remove spaces from the selected operator label and require the existing complete-label
  rule;
- select `plate_crop` as rectified, otherwise `plate_crop_original` as native;
- validate the filename with `validate_snapshot_filename`;
- read the crop from `state.snapshot_dir`, compute SHA-256, and omit missing/invalid images with a
  diagnostic field instead of creating evidence;
- return the latest annotation version, or a proposal generated from the label when absent.

Use pagination and the existing camera/date query style. Keep queue counts based on canonical
`plate_read_id`, not duplicated crop variants.

- [ ] **Step 4: Implement draft save, reopen, verify, and reject.**

Use `Extension(user): Extension<User>` and register these routes only in `admin_routes`, so the
existing admin middleware enforces authorization. For `PUT`, require the latest expected version
and reject `VERIFIED` rows. For `reopen`, insert the next draft version copied from the latest
verified boxes with all boxes marked `reviewed=false` until the admin confirms them. For `verify`,
re-read and hash the source file, validate final boxes, set `VERIFIED`, reviewer ID, and
`verified_at` in one transaction. For `reject`, persist the reason and reviewer without deleting
source evidence.

- [ ] **Step 5: Add handler exports and router registration.**

Update `handlers/mod.rs` with `pub mod character_annotations; pub use character_annotations::*;`.
Add the six routes to `admin_routes` in `router.rs` and document request/response shapes with
`utoipa` attributes like the existing handler modules.

- [ ] **Step 6: Run focused and full backend tests.**

Run:

```bash
docker run --rm tilapia-backend-builder cargo test character_annotations --no-default-features
docker run --rm tilapia-backend-builder cargo test --bin alpr_backend --no-default-features
```

Expected: focused handler tests and the complete existing suite pass.

- [ ] **Step 7: Commit.**

```bash
git add backend/src/handlers/character_annotations.rs backend/src/handlers/mod.rs backend/src/router.rs
git commit -m "feat: add admin character annotation API"
```

---

### Task 3: Add verified-only annotation export

**Files:**
- Modify: `backend/src/handlers/character_annotations.rs`
- Modify: `backend/src/router.rs`
- Test: `backend/src/handlers/character_annotations.rs`

**Interfaces:**

```text
GET /api/character-annotations/export
```

Response: `application/zip` with a deterministic filename such as
`character-annotations-YYYYMMDD-HHMMSS.zip`.

ZIP entries:

```text
manifest.jsonl
class_map.txt
images/<safe-source-filename>
labels/<safe-source-filename>.txt
review_report.json
```

- [ ] **Step 1: Write failing export tests.**

Cover:

```rust
#[tokio::test]
async fn export_contains_only_latest_verified_annotations() { /* ZIP names */ }

#[tokio::test]
async fn export_excludes_draft_rejected_and_superseded_versions() { /* no stale entries */ }

#[tokio::test]
async fn export_writes_yolo_class_and_normalized_coordinates() { /* label file */ }

#[tokio::test]
async fn export_rejects_missing_source_hash_instead_of_exporting_changed_evidence() { /* error */ }
```

- [ ] **Step 2: Run focused tests and confirm failure.**

```bash
docker run --rm tilapia-backend-builder cargo test character_annotations --no-default-features
```

Expected: missing export handler/test failures.

- [ ] **Step 3: Implement deterministic export with `ZipStore`.**

Query only the greatest version per `(plate_read_id, image_variant)` whose status is
`VERIFIED`. Re-read each source crop, verify SHA-256, and add it to `ZipStore` using a safe
basename. Write YOLO lines as `class_id cx cy width height` and JSONL provenance including
`plate_read_id`, `passage_id`, label, image variant, reviewer, version, and source hash. Include
counts and skipped/error rows in `review_report.json`; never silently omit a corrupt source.

- [ ] **Step 4: Register the export route and verify response headers.**

Add `routes!(handlers::export_character_annotations)` to `admin_routes`, set `Content-Type` to
`application/zip`, and set a safe `Content-Disposition` filename.

- [ ] **Step 5: Run tests and commit.**

```bash
docker run --rm tilapia-backend-builder cargo test character_annotations --no-default-features
git diff --check
git add backend/src/handlers/character_annotations.rs backend/src/router.rs
git commit -m "feat: export verified character annotations"
```

---

### Task 4: Add frontend coordinate utilities and API client

**Files:**
- Create: `frontend/lib/character-annotations.ts`
- Create: `frontend/lib/character-annotation-utils.ts`
- Create: `frontend/lib/character-annotation-utils.test.ts`

**Interfaces:**

```ts
export type CharacterBox = {
  class_id: number;
  character: string;
  cx: number;
  cy: number;
  width: number;
  height: number;
  reviewed: boolean;
  source: 'proposal' | 'manual';
};

export type CharacterAnnotationDetail = {
  plate_read_id: number;
  label: string;
  image_variant: 'rectified' | 'native';
  source_filename: string;
  source_sha256: string;
  version: number;
  status: 'DRAFT' | 'VERIFIED' | 'REJECTED' | null;
  boxes: CharacterBox[];
  proposal_boxes: CharacterBox[];
};

export function normalizedToPixels(box: CharacterBox, width: number, height: number): PixelBox;
export function pixelsToNormalized(box: PixelBox, width: number, height: number): CharacterBox;
export function validateLocalBoxes(boxes: CharacterBox[], label: string, requireReviewed: boolean): string[];
```

API functions use `AXIOS_INSTANCE` and return typed JSON:

```ts
getCharacterAnnotationQueue(params): Promise<CharacterAnnotationQueueResponse>
getCharacterAnnotation(id): Promise<CharacterAnnotationDetail>
saveCharacterAnnotation(id, payload): Promise<CharacterAnnotationDetail>
reopenCharacterAnnotation(id, version): Promise<CharacterAnnotationDetail>
verifyCharacterAnnotation(id, version): Promise<CharacterAnnotationDetail>
rejectCharacterAnnotation(id, version, reason): Promise<CharacterAnnotationDetail>
downloadCharacterAnnotationExport(): Promise<Blob>
```

- [ ] **Step 1: Write failing TypeScript utility tests.**

Add tests for:

```ts
test('round-trips normalized boxes through displayed image pixels', () => { /* assert within 1e-6 */ });
test('clamps only editor pointer coordinates before creating a box', () => { /* bounds */ });
test('proposal boxes remain unreviewed', () => { /* source and reviewed */ });
test('local final validation blocks missing review and label mismatch', () => { /* errors */ });
```

- [ ] **Step 2: Run tests and confirm failure.**

Run:

```bash
cd frontend
node --experimental-strip-types --test lib/character-annotation-utils.test.ts
```

Expected: module-not-found failure.

- [ ] **Step 3: Implement pure coordinate/validation helpers.**

Use the same `[0,1]` normalized box convention as the Rust API. Keep pointer coordinates in
rendered image pixels; convert only at API boundaries. Do not silently repair final boxes;
return explicit errors for non-finite, zero-size, out-of-bounds, class-map, and review-state
problems.

- [ ] **Step 4: Implement the Axios client.**

Use the existing auth-aware `AXIOS_INSTANCE`; do not add a separate fetch client or dependency.
For the export function, return the response blob and preserve server error text for the UI.

- [ ] **Step 5: Run utility tests and TypeScript checking.**

```bash
cd frontend
node --experimental-strip-types --test lib/character-annotation-utils.test.ts
pnpm exec tsc -b
```

- [ ] **Step 6: Commit.**

```bash
git add frontend/lib/character-annotations.ts \
  frontend/lib/character-annotation-utils.ts \
  frontend/lib/character-annotation-utils.test.ts
git commit -m "feat: add character annotation frontend primitives"
```

---

### Task 5: Build the admin Character OCR workspace

**Files:**
- Create: `frontend/src/components/CharacterAnnotationWorkspace.tsx`
- Modify: `frontend/src/App.tsx`

**Interfaces:**

`CharacterAnnotationWorkspace` is a self-contained admin component that consumes the API client
from Task 4 and exposes no production OCR state. It uses existing `Card`, `Button`, `Badge`,
`Input`, `Dialog`, and icon components; no canvas library is added.

- [ ] **Step 1: Write the initial component tests or utility assertions for editor gating.**

Add tests around the extracted pure callbacks/helpers for:

```ts
test('verify is disabled while any box is unreviewed', () => { /* true */ });
test('verify is enabled only when local boxes match the label', () => { /* false/true */ });
test('reopen does not mutate the displayed verified version locally', () => { /* new draft */ });
```

- [ ] **Step 2: Run the focused frontend test and confirm failure.**

```bash
cd frontend
node --experimental-strip-types --test lib/character-annotation-utils.test.ts
```

Expected: failures for the new editor-gating helpers.

- [ ] **Step 3: Implement the queue panel.**

Fetch paginated queue data and render status filters, camera/date filters, progress counts, and
one canonical crop per History row. Selecting a row loads detail data and resets local pointer
state. Show loading, empty, unauthorized, conflict, and source-missing states explicitly.

- [ ] **Step 4: Implement the image overlay editor.**

Render the crop with an absolutely positioned overlay whose dimensions follow the displayed
image. Render proposal/manual boxes with different borders and labels. Support pointer drag to
create a box, handle drag to resize, box selection, delete, class picker, reviewed toggle, and
keyboard character shortcuts. Use utility conversions for every pointer/box operation.

The proposal must remain visually marked provisional. `Konfirmasi semua box` only changes local
review flags; the server still validates final verification.

- [ ] **Step 5: Implement draft, verify, reject, skip, reopen, and export actions.**

- `Simpan Draft` calls `PUT` with the current expected version and preserves the returned version.
- `Verifikasi & Lanjut` calls local validation first, then `POST verify`; on success refetches the
  queue and selects the next pending item.
- `Reject` requires a non-empty reason and calls `POST reject`.
- A verified item shows `Buka versi baru`, which calls `POST reopen` and loads the new draft.
- `Export verified dataset` downloads the ZIP as a browser file; it does not start training.
- HTTP 409 conflicts keep local edits and display a reload/reopen action.

- [ ] **Step 6: Add the admin-only top-level tab in `App.tsx`.**

Import `CharacterAnnotationWorkspace`, add a `Character OCR` `TabsTrigger` inside the existing
`isAdmin` conditional, and add its `TabsContent`. Keep the existing tab grid responsive and do
not change non-admin tab counts or behavior.

- [ ] **Step 7: Run frontend tests and build.**

```bash
cd frontend
node --experimental-strip-types --test lib/character-annotation-utils.test.ts
pnpm exec tsc -b
pnpm run build
```

Expected: utility tests pass, TypeScript succeeds, and Vite produces a production build.

- [ ] **Step 8: Commit.**

```bash
git add frontend/src/components/CharacterAnnotationWorkspace.tsx frontend/src/App.tsx
git commit -m "feat: add admin character annotation workspace"
```

---

### Task 6: Integrate, document, and verify the end-to-end workflow

**Files:**
- Modify: `docs/TRAIN_OCR.md`
- Modify: `docs/SPRINT_STATUS.md`
- Modify: `docs/SPRINT2_YOLO_CHARACTER_OCR_RESULT.md` if status wording needs updating
- Test: existing backend and frontend tests plus an admin smoke test

**Interfaces:**

The finished workflow is:

```text
History verified/corrected
  -> Character OCR (admin)
  -> draft/proposal review
  -> verified annotation version
  -> Download verified dataset ZIP
  -> offline check/benchmark/training
```

- [ ] **Step 1: Add operator documentation.**

Document in `docs/TRAIN_OCR.md`:

- where the Character OCR tab appears;
- that only admins can annotate;
- rectified/native canonical-crop selection;
- proposal boxes are not ground truth;
- draft and immutable verified-version behavior;
- export button and offline-only training boundary;
- how to handle expiry/unrelated text and rejected crops.

Update `docs/SPRINT_STATUS.md` to distinguish the integrated annotation workspace from the still
blocked model/dataset benchmark gate.

- [ ] **Step 2: Run backend regression and frontend verification.**

```bash
docker run --rm tilapia-backend-builder cargo test --bin alpr_backend --no-default-features
cd frontend
node --experimental-strip-types --test lib/character-annotation-utils.test.ts
pnpm exec tsc -b
pnpm run build
cd ..
git diff --check
```

- [ ] **Step 3: Run an authenticated smoke test against the local stack.**

Use an admin login token and verify:

```text
GET  /api/character-annotations/queue       -> 200 for admin
GET  /api/character-annotations/queue       -> 403 for non-admin
GET  /api/character-annotations/{id}        -> canonical crop + proposal
PUT  /api/character-annotations/{id}        -> DRAFT
POST /api/character-annotations/{id}/verify -> validation error until reviewed
POST /api/character-annotations/{id}/verify -> VERIFIED after reviewed valid boxes
GET  /api/character-annotations/export      -> ZIP containing only verified latest rows
```

Do not call any model-install or production OCR activation endpoint during this smoke test.

- [ ] **Step 4: Confirm production isolation.**

```bash
git diff --name-only 891d73d..HEAD
find backend/models -maxdepth 1 -type f -printf '%f\n' | sort
```

Expected: only the new migration/domain/handlers/frontend/docs are in the feature commits; no
character ONNX model is added, selected, or loaded by Rust production.

- [ ] **Step 5: Commit documentation and final verification record.**

```bash
git add docs/TRAIN_OCR.md docs/SPRINT_STATUS.md docs/SPRINT2_YOLO_CHARACTER_OCR_RESULT.md
git commit -m "docs: document integrated character annotation workflow"
```

The final report must state test output, whether a real admin-reviewed annotation was exported,
and that model training/activation remains a separate approval gate.

---

## Plan self-review

- **Spec coverage:** persistence/versioning is Task 1; admin API and authorization are Task 2;
  verified-only ZIP export is Task 3; normalized coordinate handling is Task 4; queue/editor and
  admin tab are Task 5; operator documentation, smoke tests, and production isolation are Task 6.
- **No placeholders:** every task names concrete files, routes, types, commands, and expected
  outcomes. No step relies on an unspecified helper or dependency.
- **Type consistency:** the Rust `CharacterBox` JSON shape is shared by the API and frontend
  `CharacterBox`; `expected_version` is used consistently for draft, verify, reject, and reopen;
  `source_sha256` is generated by the domain helper and checked by handlers.
- **Scope:** the plan does not modify the production OCR path or add a model. The frontend is the
  single operator workflow; offline training remains intentionally outside the application.
