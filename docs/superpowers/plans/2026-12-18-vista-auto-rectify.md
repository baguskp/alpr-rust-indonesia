# VISTA Auto Rectify Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Make automatic plate perspective correction select validated physical quadrilaterals, preserve manual four-point correction, expose metadata, and verify the behavior with synthetic fixtures without changing production evidence.

**Architecture:** Keep OpenCV rectification in `alpr-ocr/app.py`, with small pure helpers for point validation, ordering, preprocessing, candidate extraction, scoring, and warp metadata. Rust remains the authenticated file/HTTP bridge and forwards response headers in a backwards-compatible JSON response. React renders the original crop plus optional corner overlay and distinguishes successful methods from geometry/service failures.

**Tech Stack:** Python 3.12, FastAPI, OpenCV, NumPy, Rust Axum/reqwest/serde, React/TypeScript/Vite, Vitest, Docker.

**Spec:** `docs/superpowers/specs/2026-12-18-vista-auto-rectify-design.md`

## Global Constraints

- Preserve the original crop and snapshot; all rectified images are derived previews.
- Manual four-point input takes precedence over automatic candidate selection.
- Bounding boxes are not successful physical quadrilateral evidence.
- No new model, dependency, migration, RTSP change, or OCR runtime change.
- Automatic failure must return HTTP 422 and leave the manual editor available.
- Synthetic metrics must not be presented as CCTV accuracy.

---

### Task 1: Establish deterministic synthetic fixtures and geometry tests

**Files:**
- Create: `alpr-ocr/test_rectify.py`
- Modify: `alpr-ocr/app.py` only if test imports require exported pure helpers

**Interfaces:**
- Produces synthetic reference images with four known corners and independent horizontal markers.
- Tests the point validator/orderer and `/rectify` behavior without network or production data.

- [x] **Step 1: Write failing tests for point validation and ordering**

Add tests for valid TL/TR/BR/BL points, duplicate points, collinear points, outside-image points, non-finite points, and a reversed point order. Assert valid points are returned in TL/TR/BR/BL order and invalid points raise the explicit validation error.

- [x] **Step 2: Run the focused tests and verify the expected failure**

Run:

```bash
cd alpr-ocr
python -m pytest test_rectify.py -q
```

Expected: FAIL because the pure validation helpers do not exist yet.

- [x] **Step 3: Add the synthetic warp fixture tests**

Create a white/black/gray fixture with four corner markers and horizontal text-like lines, apply a known trapezoid or parallelogram warp, and assert the reference quadrilateral is available for later endpoint tests. Include a metric helper that measures corner error as a fraction of plate diagonal and line tilt from marker coordinates.

- [x] **Step 4: Keep the fixture tests red for the missing implementation**

Run the same command and confirm failures identify missing geometry behavior rather than fixture/import errors.

---

### Task 2: Implement validated manual rectification and metadata helpers

**Files:**
- Modify: `alpr-ocr/app.py`
- Test: `alpr-ocr/test_rectify.py`

**Interfaces:**
- `validate_points(points, width, height) -> np.ndarray` raises `ValueError` for malformed, non-finite, duplicate, outside, non-convex, collinear, or degenerate points.
- `order_points(points) -> np.ndarray` returns TL/TR/BR/BL.
- `warp_candidate(img, points) -> (warped, ordered, score)` returns the original-image warp and a normalized geometry score.

- [x] **Step 1: Implement the minimum helpers to satisfy the geometry tests**

Use finite numeric conversion, a small resolution-scaled uniqueness tolerance, convex-hull/area checks, cross-product sign consistency, image-bound checks, and side-length/aspect constraints. Do not run automatic selection when a manual header is present.

- [x] **Step 2: Run the focused tests and verify they pass**

Run:

```bash
cd alpr-ocr
python -m pytest test_rectify.py -q
```

Expected: PASS for valid ordering and all invalid manual cases.

- [x] **Step 3: Add manual header contract tests**

Send percentage and pixel `x-rectify-points` values to the FastAPI route using a test client. Assert both produce a WebP response, use the supplied points, and return `X-Rectify-Method: manual`, `X-Rectify-Points`, and `X-Rectify-Score`.

- [x] **Step 4: Run the tests and confirm invalid manual input returns HTTP 400**

Run the focused test command. Expected: valid manual cases PASS and malformed/duplicate/collinear/out-of-bounds cases return 400 without a traceback.

---

### Task 3: Implement multi-candidate automatic OpenCV selection

**Files:**
- Modify: `alpr-ocr/app.py`
- Test: `alpr-ocr/test_rectify.py`

**Interfaces:**
- `preprocess_variants(img) -> list[tuple[str, np.ndarray]]` returns CLAHE, adaptive normal/inverted, Canny/closing, and color masks using kernels scaled to crop size.
- `extract_candidates(mask, image_shape) -> list[np.ndarray]` tries epsilon 1%, 2%, 3%, and 4%, validates quadrilaterals, and de-duplicates them.
- `score_candidate(img, edges, points) -> float` uses one documented weight/threshold block.
- `select_candidate(img) -> (points, score, method) | None` returns only a validated physical quadrilateral.

- [x] **Step 1: Add failing fixture tests for white, yellow, black, flat, bumper-dominant, and no-edge inputs**

For each synthetic plate, assert automatic selection returns four points near the known corners and a method of `perspective`. For the bumper-only and blank/blurred fixtures, assert selection returns `None`.

- [x] **Step 2: Run the focused tests and confirm the expected failures**

Run:

```bash
cd alpr-ocr
python -m pytest test_rectify.py -q
```

Expected: automatic-selection tests FAIL because the multi-candidate helpers do not exist.

- [x] **Step 3: Implement preprocessing, contour extraction, de-duplication, and scoring**

Use only transformed images for detection. Keep the original crop for `warpPerspective`. Score edge support along all four sides, convex geometry, aspect ratio, contrast/character evidence, center/area plausibility, and penalize candidates touching the crop boundary or resembling the bumper frame. Do not use FastALPR bbox as a successful result.

- [x] **Step 4: Add automatic FastAPI route behavior**

Use `select_candidate`; return 422 when no candidate passes the minimum score. Return WebP plus `X-Rectify-Method: perspective`, score, and ordered pixel points on success.

- [x] **Step 5: Run tests and record synthetic metrics**

Run:

```bash
cd alpr-ocr
python -m pytest test_rectify.py -q -vv
```

Record maximum corner error and post-warp line tilt for each fixture. The acceptance target is <=3% diagonal corner error and <=2° line tilt for clean trapezoid/parallelogram fixtures.

---

### Task 4: Preserve and expose metadata through Rust

**Files:**
- Modify: `backend/src/lpr/services/snapshot.rs`
- Modify: `backend/src/handlers/plates.rs`
- Test: Rust compile/check and an HTTP contract test if the existing test harness supports it

**Interfaces:**
- `rectify_crop_on_demand` returns a derived filename plus optional `method`, `score`, and `points` metadata.
- Existing clients may continue using `filename`; new fields are optional.
- HTTP 422 from the sidecar maps to a geometry-specific application error; timeout/connection/5xx maps to service-unavailable text.

- [x] **Step 1: Add a Rust serialization/contract test for optional metadata**

Construct the response type with only `filename` and with all metadata, serialize both, and assert old JSON remains valid while new fields are optional.

- [x] **Step 2: Run the Rust test and verify the new test fails before implementation**

Run:

```bash
cd backend
cargo test --lib rectify -- --nocapture
```

If native Windows linking fails, run the equivalent backend Docker build and document the linker limitation.

- [x] **Step 3: Parse sidecar response headers and write the same derived file name**

Keep the existing `<crop_stem>_rectified.webp` path and snapshot validation. Return metadata without changing the source crop. Preserve the current request header format for manual points.

- [x] **Step 4: Implement explicit error mapping**

Do not turn HTTP 422 into a successful image. Return the geometry message required by the UI; retain service failure distinction in the API error text/logging.

- [x] **Step 5: Run backend verification**

Run:

```bash
docker compose build backend
```

Then run available Rust tests in the backend container or `cargo check` where linker support permits.

---

### Task 5: Add React metadata, corner overlay, and failure-state behavior

**Files:**
- Modify: `frontend/src/components/PlateCorrectDialog.tsx`
- Modify: `frontend/src/components/PerspectiveCropEditor.tsx`
- Create or modify: `frontend/src/components/perspective-rectify-utils.ts` and its test if coordinate helpers are extracted
- Test: `frontend/src/components/PlateCorrectDialog`/utility tests according to existing Vitest setup

**Interfaces:**
- Overlay coordinates are normalized against the rendered image element's actual `getBoundingClientRect`, not the modal/container width.
- Derived preview state contains source transaction id, method, score, points, and object URL.
- Changing transaction or closing/reopening revokes old object URLs and clears overlay/preview state.

- [x] **Step 1: Add failing frontend tests for coordinate mapping and stale-state clearing**

Test that normalized points map to the actual image rectangle, that a failed rectify clears an older preview, and that a transaction change cannot display the previous transaction's metadata.

- [x] **Step 2: Run the focused frontend tests and verify failure**

Run:

```bash
cd frontend
npm test -- --run perspective-rectify
```

Expected: FAIL for the new behaviors before implementation.

- [x] **Step 3: Parse and render response metadata**

Read optional response headers or Rust JSON fields, display method/score, and add a `Tampilkan sudut` control on the original crop. Label automatic perspective, manual, crop, and rotation-only methods distinctly.

- [x] **Step 4: Implement safe errors and state reset**

On geometry failure, revoke/remove the old derived URL and display exactly `Sudut plat belum terdeteksi dengan yakin. Gunakan Atur 4 titik.` Keep the manual editor open/available. Do not modify OCR text, verification state, or source image.

- [x] **Step 5: Run frontend tests and build**

Run:

```bash
cd frontend
npm test -- --run
npm run build
```

Expected: existing tests and new coordinate/state tests PASS; build completes with only existing non-blocking bundle warnings if present.

---

### Task 6: Run full verification and produce the acceptance report

**Files:**
- Modify: `docs/VISTA_AUTO_RECTIFY_RESULT.md`

- [x] **Step 1: Run Python tests and record pass/fail/blocked results**

Run the focused rectification tests and existing sidecar tests. Record exact commands and output summaries.

- [x] **Step 2: Run Rust checks/build**

Run `cargo test`/`cargo check` where available and `docker compose build backend`; record any Windows linker limitation separately from test failures.

- [x] **Step 3: Run frontend tests/build**

Run the full Vitest suite and Vite build. Confirm Gray, ESRGAN, character correction, and verification flows remain covered by existing tests/build checks.

- [x] **Step 4: Run local sidecar integration checks**

Use synthetic fixtures to call `/rectify` in automatic and manual modes. Verify WebP content, metadata headers, 422 behavior, and that the original fixture bytes are unchanged.

- [x] **Step 5: Write before/after metrics and acceptance results**

Document the proven root cause, changed files, exact commands, synthetic before/after metrics, passed criteria, failed criteria, and CCTV/VISTA validation status. Explicitly state if no real VISTA crop was available.

- [x] **Step 6: Run `git diff --check` and inspect scope**

Confirm no production data, runtime artifacts, model files, or unrelated RTSP/OCR changes were added.
