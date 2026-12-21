# Display Crop Preview Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show the native plate crop on the group display before OCR/voting finishes, then update the same card with the final result.

**Architecture:** Add a display-only broadcast channel carrying tagged preview/result messages. The inference worker saves and emits a native crop as soon as a bbox is available, carrying the preview identity through the final `PlateEvent`; the existing History, webhook, gate, and plate broadcast remain final-only. The group WebSocket filters updates by camera membership, and the React display upserts by `preview_id`.

**Tech Stack:** Rust/Axum, Tokio broadcast, existing WebP snapshot helpers, React/TypeScript, existing WebSocket.

**Spec:** `docs/superpowers/specs/2026-12-21-display-crop-preview-design.md`

## Global Constraints

- Preview messages must never create History rows, webhooks, or gate actions.
- The original crop remains immutable and is reused for final persistence.
- Do not add dependencies.
- Combined `fastalpr` detection+OCR remains final-only in this phase.
- Existing normal `/api/ws?token=...` clients must keep receiving their current message shapes.

---

### Task 1: Add tested preview identity and crop persistence fields

**Files:**
- Modify: `backend/src/models.rs` (`PlateEvent`, `PlateCandidate`)
- Modify: `backend/src/lpr/pipeline.rs` constructors
- Modify: `backend/src/lpr/fastalpr.rs` constructors
- Test: `backend/src/lpr/system.rs` unit tests

**Interfaces:**
- `PlateCandidate` produces optional `display_preview_id` and `display_preview_crop` for candidates found through a pre-OCR preview path.
- `PlateEvent` carries the same optional values into the async persistence worker.

- [x] **Step 1: Write the failing test** for bbox overlap deduplication: overlapping detections from the same camera reuse a preview, while separated boxes do not.
- [x] **Step 2: Run the focused backend test and verify it fails** because the preview helper/fields do not exist.
- [x] **Step 3: Implement the smallest helper and optional fields**, initializing fields to `None` in all existing candidate/event constructors.
- [x] **Step 4: Run the focused test and full backend test suite**, confirming green.
- [x] **Step 5: Commit** the model/helper change.

### Task 2: Emit display preview/result messages through a display-only channel

**Files:**
- Modify: `backend/src/models.rs` (serializable display update types)
- Modify: `backend/src/state.rs` (`display_tx`)
- Modify: `backend/src/main.rs` (channel initialization and LPR wiring)
- Modify: `backend/src/lpr/system.rs` (preview/result sends)
- Modify: `backend/src/handlers/ws.rs` (group-only subscription/filtering)
- Test: `backend/src/handlers/ws.rs` or `backend/src/lpr/system.rs`

**Interfaces:**
- `GroupDisplayUpdate` serializes as `display_preview` or `display_result`.
- `start_lpr_system` receives a `broadcast::Sender<GroupDisplayUpdate>`.
- Group WebSocket clients receive display updates only after camera membership is confirmed; normal user WebSocket clients are unchanged.

- [x] **Step 1: Write the failing serialization/filter test** for preview and result message types.
- [x] **Step 2: Run the focused test and verify the expected missing-interface failure.**
- [x] **Step 3: Add the channel/types and group-only WebSocket branch.**
- [x] **Step 4: Emit a result update after the final History row exists, without changing webhook/gate flow.**
- [x] **Step 5: Run backend tests and commit.

### Task 3: Save and emit the native crop before OCR

**Files:**
- Modify: `backend/src/lpr/services/snapshot.rs` (reuse-friendly crop save helper if needed)
- Modify: `backend/src/lpr/system.rs` (Rust and `fastalpr-ocr` detection paths)
- Modify: `backend/src/lpr/pipeline.rs` (carry preview metadata onto recognized candidates)
- Test: `backend/src/lpr/system.rs` or snapshot tests

**Interfaces:**
- Preview save returns an immutable filename before OCR starts.
- Rust/`fastalpr-ocr` candidates carry that filename and preview ID into `PlateEvent`.
- The final persistence worker uses the saved preview crop as `plate_crop_original` instead of encoding the same crop again.

- [x] **Step 1: Write the failing test** that a candidate with a preview crop persists that path as the original crop and leaves the preview absent when saving fails.
- [x] **Step 2: Run the focused test and verify it fails.**
- [x] **Step 3: Save the native crop before recognition, emit one deduplicated preview event, and attach metadata to the candidate/event.**
- [x] **Step 4: Reuse the path in final persistence; keep the old save path as fallback when no preview exists.**
- [x] **Step 5: Run full backend tests and commit.**

### Task 4: Upsert preview cards in the group display

**Files:**
- Modify: `frontend/src/components/CameraGroupDisplay.tsx`
- Test: `frontend/src/components/CameraGroupDisplay.test.tsx` or an extracted pure display-update utility test

**Interfaces:**
- Preview messages create/update a card keyed by `preview_id`.
- Result messages replace the matching preview card and preserve its crop path.
- Existing HTTP-loaded final events continue to render normally.

- [x] **Step 1: Write the failing test** for preview then result upsert producing one card with final plate data.
- [x] **Step 2: Run the focused test and verify it fails.**
- [x] **Step 3: Implement a small pure upsert helper and wire WebSocket message handling to it.**
- [x] **Step 4: Render `Memproses...` for previews and remove stale previews after the timeout.**
- [x] **Step 5: Run frontend build/tests and commit.**

### Task 5: Integration verification and deployment

**Files:**
- Modify: none beyond prior tasks.

- [x] **Step 1: Run the complete backend test suite.**
- [x] **Step 2: Run the frontend production build.**
- [x] **Step 3: Build and recreate backend/frontend containers; restart frontend after backend recreation.**
- [x] **Step 4: Verify host `/api/health` is 200 and inspect container logs for preview/display errors.**
- [x] **Step 5: Commit any final test-only adjustments and report the FastALPR combined-path limitation.**

**Verification note:** The frontend package has no test runner configured, so the display upsert logic was verified by TypeScript production builds; backend wire-contract and bbox-deduplication tests cover the server side.
