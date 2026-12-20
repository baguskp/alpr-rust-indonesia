# Sprint Completion Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans (inline execution is selected for this session). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Finish the remaining Sprint 1 implementation and verify the existing ALPR stack without making unsupported field-accuracy claims.

**Architecture:** Keep runtime counters atomic and add a bounded per-camera engine/model dimension map. Keep operator evidence additive in SQLite and use the existing diagnostics JSON as the source for reproducible baseline CSV reports. Verify Rust tests in the Linux Docker builder because native Windows linking is broken in this workspace.

**Tech Stack:** Rust/Axum, SQLite/SQLx migrations, Python stdlib tests, Docker Compose, ONNX Runtime.

**Spec:** `docs/SPRINT1_PHASE0_BASELINE.md`, `docs/SPRINT1_CORRECTION_PROVENANCE.md`, and `docs/SPRINT1_OCR_BENCHMARK_DATASET.md`.

## Global Constraints

- Preserve original evidence and historical rows.
- Operator verification is authoritative; unverified data never becomes training evidence.
- Additive migrations only; preserve existing API fields.
- Keep engine/model dimensions bounded and out of metric-name cardinality.
- Do not promote or replace production models automatically.
- Do not claim CCTV accuracy without a labeled replay/dataset.

---

### Task 1: Complete bounded engine/model metrics

**Files:** `backend/src/metrics.rs`, `backend/src/lpr/system.rs`, `tools/baseline_report.py`.

- [x] Add a failing Rust test for per-camera engine/model counters.
- [x] Implement bounded dimensions and expose them in per-camera and aggregate diagnostics.
- [x] Include dimensions in baseline CSV rows.
- [x] Run the full Rust test suite in the Docker builder (65 passed).

### Task 2: Runtime and migration acceptance

**Files:** existing migrations and docs only unless verification finds a defect.

- [x] Run Python migration/provenance tests.
- [x] Build the production backend image.
- [x] Restart the local backend and verify health/dashboard HTTP responses.
- [x] Record the unavailable native/field checks explicitly.

### Task 3: Final review checkpoint

- [x] Confirm clean git status and separate commits by phase.
- [x] Review the final diff for accidental model/config/UI changes.
- [x] Stop before unscoped Sprint 2 work unless a concrete Sprint 2 specification exists.
