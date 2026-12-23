# LPR Responsiveness Phase 1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reduce Live View and History latency without changing the OCR model, thresholds, crop input, voting rules, evidence fields, or final recognition results.

**Architecture:** Keep the single Rust inference worker and existing result-selection logic. Remove optional evidence rectification from the hot inference path, let the existing persistence fallback create the same rectified evidence after the original crop is saved, publish the persisted History/WebSocket result before slower group-display bookkeeping, and overlap independent full-frame/crop writes.

**Tech Stack:** Rust, Tokio, Axum WebSocket broadcasts, SQLx SQLite, ONNX Runtime, existing backend unit tests.

**Spec:** Approved Phase 1 design in the conversation after the runtime profiling audit.

## Global Constraints

- Do not change detector/OCR models, model providers, thresholds, preprocessing, voting, debounce, passage grouping, or correction semantics.
- Preserve `plate_crop_original`, full-frame evidence, rectified crop persistence, group-display persistence, and webhook behavior.
- Keep all existing unrelated working-tree changes intact.
- Do not add dependencies.
- Verify with `git diff --check`, Rust formatting, backend tests in Docker, and live runtime metrics.

---

### Task 1: Publish History and display results before group bookkeeping

**Files:**
- Modify: `backend/src/lpr/system.rs`
- Test: `backend/src/lpr/system.rs` unit tests

**Interfaces:**
- Add a small helper that broadcasts a `PlateRead` to the normal History stream and the group-display result stream using the already-persisted read.
- Call the helper immediately after `db::log_read` succeeds, before `record_group_display_events` performs group membership/dedupe queries.

- [ ] **Step 1: Write the failing test**

Add a unit test that constructs a minimal `PlateRead`, calls the publication helper, receives from both broadcast channels, and asserts that both payloads contain the same read id and plate.

- [ ] **Step 2: Run the focused test and verify it fails**

Run from `backend/`:

```bash
cargo test publish_read_updates --lib
```

Expected: compile failure because the helper is not defined yet.

- [ ] **Step 3: Implement the minimal helper and move the call site**

Create a helper that sends the cloned `PlateRead` to `plate_tx` and sends `GroupDisplayUpdate::Result` to `display_tx` using the existing fields. Invoke it directly after `db::log_read` and before `record_group_display_events`; leave group persistence awaited afterward.

- [ ] **Step 4: Run the focused test**

```bash
cargo test publish_read_updates --lib
```

Expected: PASS.

- [ ] **Step 5: Commit-ready checkpoint**

Inspect the diff and confirm no OCR or database field values changed.

### Task 2: Remove evidence rectification from the inference hot path

**Files:**
- Modify: `backend/src/lpr/system.rs`
- Modify: `backend/src/lpr/pipeline.rs`
- Modify: `backend/src/lpr/fastalpr.rs` only if required by the compiler
- Test: `backend/src/lpr/pipeline.rs` or `backend/src/lpr/system.rs` unit tests

**Interfaces:**
- `PlateCandidate` remains an OCR candidate; it must not carry an eagerly encoded rectified-evidence byte buffer through the inference worker.
- `PlateEvent.rectified_crop` remains available for persistence compatibility, but normal runtime candidates leave it `None` so the existing `rectify_crop_on_demand` persistence fallback is used.

- [ ] **Step 1: Write the failing regression test**

Add a focused test for the candidate contract: an OCR candidate produced by the normal local recognition path has no eager `rectified_crop` payload. The test must fail against the current implementation because `recognize_crop` currently encodes the evidence crop into the candidate.

- [ ] **Step 2: Run the focused test and verify it fails for the expected reason**

```bash
cargo test candidate_does_not_carry_eager_rectified_evidence --lib
```

Expected: FAIL on the assertion that the candidate carries no rectified bytes.

- [ ] **Step 3: Implement the minimal change**

Stop generating `rectified_crop` bytes in `PlateCandidate` and remove the synchronous `rectify_image_for_ocr` calls from both local Rust and `fastalpr-ocr` branches. Keep OCR on the exact same original crop. Leave the persistence branch's existing `rectify_crop_on_demand` fallback enabled so `plate_crop` is still generated after `plate_crop_original`.

- [ ] **Step 4: Run the focused test**

```bash
cargo test candidate_does_not_carry_eager_rectified_evidence --lib
```

Expected: PASS.

- [ ] **Step 5: Run related LPR tests**

```bash
cargo test lpr::pipeline::tests lpr::system::dedupe_tests --lib
```

Expected: PASS with no change to OCR text, confidence, bbox, voting, or event selection tests.

### Task 3: Overlap independent History evidence writes

**Files:**
- Modify: `backend/src/lpr/system.rs`
- Test: existing backend tests plus a focused helper test if a helper is extracted

**Interfaces:**
- Full-frame snapshot and original crop are independent writes from the same immutable `VideoFrame` and may run concurrently.
- Rectification still starts only after the original crop path exists, preserving the current evidence chain.

- [ ] **Step 1: Write a failing helper-level test if needed**

If the implementation extracts a small join helper, test that it returns both snapshot and original-crop paths and propagates an absent write result without changing the other path. Do not add timing-dependent tests.

- [ ] **Step 2: Verify the test fails before implementation**

Run the focused test and confirm the helper is not yet present.

- [ ] **Step 3: Implement with `tokio::join!`**

Start `snapshot::save` and `persist_event_crop` together, await both, then run rectification/enhancement and insert the same database fields as before.

- [ ] **Step 4: Run backend tests**

```bash
cargo test lpr::system::dedupe_tests --lib
```

Expected: PASS.

### Task 4: Format, verify, and compare runtime behavior

**Files:**
- Modify only files from Tasks 1–3.

- [ ] **Step 1: Run formatting and diff checks**

```bash
cargo fmt --all -- --check
git diff --check
```

- [ ] **Step 2: Run the full backend test suite in the repository's Docker test environment**

Use the AGENTS.md Docker command with `SQLX_OFFLINE=true cargo test --locked`.

- [ ] **Step 3: Rebuild and recreate only the backend container**

Use the documented Compose build/up sequence, then restart frontend/nginx as required.

- [ ] **Step 4: Compare runtime metrics**

Check `/api/health` before and after a 30-second window. Confirm queue depth remains near zero, frame drops do not rise materially, OCR candidate/output counts remain consistent, and History/group results still arrive.

- [ ] **Step 5: Review the final diff**

Confirm no unrelated working-tree files were changed and report any remaining risk, especially the fact that rectified evidence now completes asynchronously relative to inference.

---

## Phase 1 continuation: remove remaining inference-worker blocking work

### Task 5: Make preview crop persistence nonblocking

- [ ] Add a regression test showing a full preview queue returns immediately instead of waiting.
- [ ] Move preview crop saving to a bounded async worker; the inference worker only schedules a preview with `try_send`.
- [ ] Preserve preview IDs, deduplication, and `GroupDisplayUpdate::Preview` payloads.

### Task 6: Make correction-hit statistics nonblocking

- [ ] Add a regression test for nonblocking correction-hit enqueue behavior.
- [ ] Replace the inference worker's synchronous SQLite update with a bounded async writer.
- [ ] Keep correction lookup/application and correction semantics unchanged.

### Task 7: Expose stage latency without changing recognition behavior

- [ ] Add metric tests for preprocessing, recognition, and initial persistence latency fields.
- [ ] Instrument only existing stage boundaries; do not change thresholds, models, or timing rules.
- [x] Verify JSON compatibility and run the full backend/frontend verification suite.

## Phase 1 execution status

- [x] Preview crop saving moved off the inference worker into a bounded asynchronous worker.
- [x] Correction-hit writes moved off the inference worker into a bounded asynchronous writer.
- [x] Preprocess, recognition, and initial persistence latency are exposed under `stage_latency_ms`.
- [x] Backend rebuilt and recreated; `/api/health` returned HTTP 200 with zero frame drops in the runtime sample.
- [x] Backend: 149 tests passed; frontend: 35 tests passed and production build succeeded.
- [ ] A real passing-vehicle event was not available during the final live sample, so persistence-stage metrics remained zero in that sample.
