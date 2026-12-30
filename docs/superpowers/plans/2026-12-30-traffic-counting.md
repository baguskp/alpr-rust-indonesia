# Traffic Counting by Camera Crossing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add optional per-camera vehicle crossing counts for entry/exit cameras without changing the existing plate-recognition behavior or requiring a readable plate.

**Architecture:** Keep the existing plate detector and OCR models unchanged. Add the Apache-2.0 OpenCV Zoo NanoDet Plus 1.5x 416 model as a separate, lazily loaded vehicle detector; run it only for `count`/`both` cameras at a fixed 1 FPS cadence. A separate traffic domain persists immutable crossing events and balance adjustments, while the existing single frame worker avoids a second full-frame ingest pipeline.

**Tech Stack:** Rust/Axum, SQLite/sqlx migrations, ONNX Runtime through `ort`, GStreamer frame pipeline, React/TypeScript, TanStack Query, Docker-based Rust verification.

**Spec:** `docs/superpowers/specs/2026-12-30-traffic-counting-design.md`

## Global Constraints

- Existing cameras default to `plate`; existing plate detection, OCR, History, `plate_crop_original`, and evidence provenance remain unchanged.
- `count` and `both` use a separate NanoDet vehicle detector; the plate detector is never used as a vehicle-count fallback.
- Supported vehicle classes are motorcycle, car, truck, and bus.
- Each counting camera has exactly one normalized count line and a fixed `entry` or `exit` direction.
- A crossing without a readable plate is still persisted and counted.
- The current balance is `opening balance + entries - exits + signed corrections`.
- Count inference runs at a fixed initial cadence of 1 FPS and is not exposed as a per-camera setting in the first version.
- Backend authorization is authoritative: traffic reads are available to Viewer/Operator/Admin; camera counting configuration and balance adjustments are Admin-only.
- No passwords, password hashes, RTSP credentials, or other secrets may appear in traffic responses, audit details, logs, or errors.
- The vehicle model must pass the local CPU/CCTV benchmark before it is enabled in production.
- Rust verification runs in Docker with `SQLX_OFFLINE=true`; use serial execution for ONNX tests.

---

### Task 1: Bundle and gate the NanoDet vehicle-model candidate

**Files:**
- Create: `backend/models/object_detection_nanodet_2022nov.onnx`
- Create: `backend/models/NANODET_LICENSE.txt`
- Create: `tools/traffic_count/benchmark_vehicle_detector.py`
- Create: `tools/traffic_count/test_benchmark_vehicle_detector.py`

**Interfaces:**
- `benchmark_vehicle_detector.py` accepts `--model`, `--input-dir`, `--output`, and optional `--threads`; it writes JSON containing model shape, frame count, class counts, median/p95 inference latency, and detection examples.
- The benchmark maps COCO IDs `2 -> car`, `3 -> motorcycle`, `5 -> bus`, and `7 -> truck`.
- The benchmark is diagnostic only; it must not modify the database or production model selection.

- [ ] **Step 1: Write benchmark-unit tests first.**

Add tests covering the pure report helpers:

```python
def test_vehicle_class_mapping_uses_only_supported_coco_classes():
    assert supported_vehicle_class(2) == "car"
    assert supported_vehicle_class(3) == "motorcycle"
    assert supported_vehicle_class(5) == "bus"
    assert supported_vehicle_class(7) == "truck"
    assert supported_vehicle_class(0) is None


def test_latency_summary_reports_median_and_p95():
    summary = summarize_latencies([10.0, 20.0, 30.0, 40.0, 50.0])
    assert summary["median"] == 30.0
    assert summary["p95"] == 50.0
```

- [ ] **Step 2: Run the focused Python tests and confirm they fail.**

Run:

```bash
docker run --rm -v "$(cygpath -w "$PWD/tools/traffic_count"):/work:ro" \
  python:3.12-slim bash -lc \
  "pip install -q pytest numpy pillow onnxruntime && \
   pytest -q /work/test_benchmark_vehicle_detector.py"
```

Expected: failure because the benchmark helpers do not exist.

- [ ] **Step 3: Download the official OpenCV Zoo NanoDet Plus 1.5x 416 FP32 artifact.**

Use the official source URL:

```text
https://media.githubusercontent.com/media/opencv/opencv_zoo/main/models/object_detection_nanodet/object_detection_nanodet_2022nov.onnx
```

Record its SHA-256 and source/license attribution in `backend/models/NANODET_LICENSE.txt`. Do not use the 1 MB INT8 artifact for the first deployment candidate because the local ONNX Runtime smoke test was slower than FP32 on this CPU.

- [ ] **Step 4: Implement the benchmark and rerun its tests.**

The script must use the NanoDet 416 input contract, support WebP/JPEG/PNG frames, filter the four supported classes, and report inference-only latency separately from image loading and post-processing. It must fail clearly if the model input/output contract is not the expected NanoDet six-head layout.

- [ ] **Step 5: Run the local candidate benchmark.**

Run against the representative full-frame sample set in Docker:

```bash
python tools/traffic_count/benchmark_vehicle_detector.py \
  --model backend/models/object_detection_nanodet_2022nov.onnx \
  --input-dir "C:/Users/IT SPV/AppData/Local/Temp/vista-fullframe-dataset-20261228/frames" \
  --output /tmp/nanodet-traffic-benchmark.json \
  --threads 1
```

The benchmark gate is: model contract passes, CPU p95 is at most 100 ms per 416x416 inference, and a manually reviewed 100-crossing sample contains no systematic missed vehicle class or false crossing pattern. If the manual sample fails, do not proceed to production enablement; keep the model as a rejected candidate and return to model selection.

- [ ] **Step 6: Run the focused tests and commit the candidate artifact.**

```bash
git add backend/models tools/traffic_count
git commit -m "chore(model): add nanodet vehicle counting candidate"
```

---

### Task 2: Add traffic configuration, event, and balance domain storage

**Files:**
- Create: `backend/migrations/20261230100000_add_traffic_counting.sql`
- Modify: `backend/src/models.rs`
- Modify: `backend/src/handlers/cameras.rs`
- Modify: `backend/src/backup/config.rs`
- Test: Rust unit tests in `backend/src/models.rs` and backup config tests

**Interfaces:**
- Camera fields are `traffic_mode TEXT NOT NULL DEFAULT 'plate'`, `traffic_direction TEXT NULL`, and `count_line TEXT NULL`.
- `traffic_mode` values are exactly `plate`, `count`, and `both`.
- `traffic_direction` values are exactly `entry` and `exit` when present.
- `count_line` stores `x1,y1,x2,y2` in 0–100 percent coordinates.
- `traffic_crossings` stores `camera_id`, `plate_read_id`, `occurred_at`, `direction`, `vehicle_class`, `detector_confidence`, `bbox`, `plate`, `evidence_path`, and `created_at`; camera and plate references use `ON DELETE SET NULL` so the event remains after history/camera cleanup.
- `traffic_balance_adjustments` stores signed `amount`, `kind` (`opening_balance` or `correction`), `reason`, `effective_at`, optional `actor_user_id`, and `created_at`.
- `Camera` and `CameraPayload` expose the three camera fields without exposing RTSP credentials.
- `TrafficMode::parse(Option<&str>) -> TrafficMode`, `TrafficDirection::parse(Option<&str>) -> Option<TrafficDirection>`, and `CountLine::parse(&str) -> Option<CountLine>` are the canonical parsers.
- `validate_traffic_config(mode: &str, direction: Option<&str>, line: Option<&str>) -> Result<(), String>` rejects incomplete `count`/`both` configurations and accepts `plate` without direction/line.
- `TrafficCameraConfig` contains the validated mode, optional direction, and optional line used by the runtime.
- `ConfigurationSnapshot` format becomes version 3; restore accepts versions 1, 2, and 3, defaulting missing traffic fields to `plate`/NULL and an empty adjustment list.

- [ ] **Step 1: Write failing domain tests.**

Add tests for:

```rust
#[test]
fn missing_traffic_mode_defaults_to_plate() {
    assert_eq!(TrafficMode::parse(None), TrafficMode::Plate);
}

#[test]
fn count_line_requires_two_distinct_points_inside_frame() {
    assert!(CountLine::parse("10,20,90,80").is_some());
    assert!(CountLine::parse("10,20,10,20").is_none());
    assert!(CountLine::parse("-1,20,90,80").is_none());
    assert!(CountLine::parse("10,20,101,80").is_none());
}

#[test]
fn count_and_both_require_direction_and_line() {
    assert!(validate_traffic_config("count", None, None).is_err());
    assert!(validate_traffic_config("both", Some("entry"), Some("10,20,90,80")).is_ok());
    assert!(validate_traffic_config("plate", None, None).is_ok());
}
```

Also add backup round-trip coverage proving a version-3 camera retains mode/direction/line and an opening-balance adjustment.

- [ ] **Step 2: Run focused Rust tests and confirm failure.**

Run in the repository's Docker Rust test container:

```bash
SQLX_OFFLINE=true cargo test traffic_mode count_line traffic_config backup -- --test-threads=1
```

Expected: compilation/test failure because the domain types and migration fields do not exist.

- [ ] **Step 3: Implement the migration and domain parsers.**

Use a new migration only; do not edit an existing migration. Add indexes for `(camera_id, occurred_at)`, `(direction, occurred_at)`, and `plate_read_id`. Add checks for supported mode/direction/kind values. Keep camera deletion history-safe.

- [ ] **Step 4: Extend models and backup configuration.**

Add typed parser helpers around the persisted strings, validation errors in Indonesian, and serde defaults for old API/backup payloads. Extend configuration export/restore queries and add `ConfigTrafficAdjustment` without changing password/hash handling.

- [ ] **Step 5: Run focused tests and commit.**

```bash
SQLX_OFFLINE=true cargo test traffic_mode count_line traffic_config backup -- --test-threads=1
git add backend/migrations backend/src/models.rs backend/src/backup/config.rs
git commit -m "feat(traffic): add counting configuration and event schema"
```

---

### Task 3: Implement NanoDet decoding and line-crossing logic as isolated Rust units

**Files:**
- Create: `backend/src/traffic/mod.rs`
- Create: `backend/src/traffic/config.rs`
- Create: `backend/src/traffic/detector.rs`
- Create: `backend/src/traffic/geometry.rs`
- Create: `backend/src/traffic/tracker.rs`
- Modify: `backend/src/main.rs` to register `mod traffic;`
- Modify: `backend/src/lpr/mod.rs` to expose only the existing ONNX session loader as `pub(crate) mod utils;`

**Interfaces:**

```rust
pub struct VehicleDetector {
    // owns one ORT NanoDet session; not one session per camera
}

impl VehicleDetector {
    pub fn new(model_path: &str) -> Result<Self, Box<dyn Error>>;
    pub fn detect(&mut self, image: &DynamicImage) -> Result<Vec<VehicleDetection>, Box<dyn Error>>;
}

pub struct VehicleDetection {
    pub bbox: [f32; 4], // x1, y1, x2, y2 in source-frame pixels
    pub confidence: f32,
    pub class: VehicleClass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleClass { Motorcycle, Car, Bus, Truck }

pub fn line_side(line: CountLine, point: Point) -> i8;
pub fn crossed_line(line: CountLine, previous: Point, current: Point) -> bool;

pub struct VehicleCrossing {
    pub track_id: u64,
    pub bbox: [f32; 4],
    pub confidence: f32,
    pub class: VehicleClass,
}

pub struct TrafficTracker { /* tracker boxes + per-track line state */ }
impl TrafficTracker {
    pub fn update(&mut self, detections: &[VehicleDetection], line: CountLine) -> Vec<VehicleCrossing>;
}
```

- [ ] **Step 1: Write failing geometry and tracker tests.**

Cover positive/negative sides, movement parallel to the line, a point exactly on the line, one crossing per track lifecycle, a vehicle with no plate, and track expiration/reacquisition:

```rust
#[test]
fn emits_one_crossing_when_bottom_center_changes_line_side() {
    let mut tracker = TrafficTracker::default();
    let line = CountLine::parse("50,0,50,100").unwrap();
    assert!(tracker.update(&[vehicle(40.0, 40.0, 49.0, 60.0)], line).is_empty());
    let crossings = tracker.update(&[vehicle(51.0, 40.0, 60.0, 60.0)], line);
    assert_eq!(crossings.len(), 1);
    assert!(tracker.update(&[vehicle(40.0, 40.0, 49.0, 60.0)], line).is_empty());
}
```

- [ ] **Step 2: Run focused tests and confirm failure.**

```bash
SQLX_OFFLINE=true cargo test traffic::geometry traffic::tracker -- --test-threads=1
```

- [ ] **Step 3: Implement NanoDet preprocessing/decoding.**

Match the official model contract: 416x416 letterbox, RGB normalization with the NanoDet mean/std, three output strides `(8,16,32)`, `reg_max = 7`, six output heads, supported COCO class filtering, per-class NMS, and mapping boxes back to the original frame. Validate the model contract at load time and return a clear error for the wrong model.

- [ ] **Step 4: Implement line geometry and tracking.**

Use the bottom-center of the vehicle box. Store the previous non-zero line side per track and a counted flag. Emit one crossing per track lifecycle; do not infer or reverse the configured camera direction. Do not use plate tracker IDs as permanent identity.

- [ ] **Step 5: Run focused tests, model warm-up, and commit.**

```bash
SQLX_OFFLINE=true cargo test traffic::geometry traffic::tracker traffic::detector -- --test-threads=1
git add backend/src/main.rs backend/src/traffic backend/src/lpr/mod.rs
git commit -m "feat(traffic): add nanodet decoding and line crossing tracker"
```

---

### Task 4: Integrate optional counting into the existing single frame worker

**Files:**
- Create: `backend/src/traffic/runtime.rs`
- Create: `backend/src/traffic/persistence.rs`
- Modify: `backend/src/lpr/system.rs`
- Modify: `backend/src/lpr/services/db.rs`
- Modify: `backend/src/main.rs`
- Modify: `backend/src/state.rs`
- Modify: `backend/src/metrics.rs`

**Interfaces:**

```rust
pub struct TrafficCrossingDraft {
    pub camera_id: i64,
    pub direction: TrafficDirection,
    pub vehicle_class: VehicleClass,
    pub detector_confidence: f32,
    pub bbox: [f32; 4],
    pub plate: Option<String>,
    pub frame: VideoFrame,
}

pub enum TrafficRuntimeError {
    ModelUnavailable(String),
    Inference(String),
    InvalidConfig(String),
}

pub struct TrafficRuntime {
    pub fn new(model_path: String) -> Self;
    pub fn process_frame(
        &mut self,
        camera: &TrafficCameraConfig,
        frame: &VideoFrame,
        rgb: &[u8],
    ) -> Result<Vec<TrafficCrossingDraft>, TrafficRuntimeError>;
}
```

- [ ] **Step 1: Write failing runtime tests with fake detections.**

Test that `plate` never calls the vehicle detector, `count` never enters the plate branch, `both` runs both branches, detector work is throttled to one call per second per camera, and a detector error produces a degraded state without a fabricated event.

- [ ] **Step 2: Run focused tests and confirm failure.**

```bash
SQLX_OFFLINE=true cargo test traffic_runtime -- --test-threads=1
```

- [ ] **Step 3: Add runtime camera-config refresh.**

Extend the existing five-second camera refresh query in `lpr/system.rs` to load `traffic_mode`, `traffic_direction`, and `count_line`. Preserve existing engine/batch refresh behavior. Validate the config before runtime use; invalid count configuration must be visible as unavailable rather than silently becoming plate-only counting.

- [ ] **Step 4: Add lazy shared model lifecycle and cadence throttling.**

Keep one `Option<VehicleDetector>` inside the existing blocking worker. Load it only when an enabled camera first requires `count`/`both`; reuse it across cameras. At most one vehicle inference per camera per second is allowed. If no camera requires it, the detector remains unloaded. If all counting cameras are switched off, drop the detector on the next config refresh.

The `count` path must bypass plate detector/OCR completely. The `both` path executes vehicle counting and the existing plate path on the same frame. The `plate` path remains byte-for-byte behaviorally equivalent apart from the new config lookup.

- [ ] **Step 5: Add non-blocking crossing persistence.**

Create a bounded `mpsc` traffic-event channel and async writer, following the existing plate persistence worker pattern. Persist a crossing even when `plate` is `None`. Save only a crossing-time evidence frame/crop when configured by the runtime; never overwrite `plate_crop_original`.

- [ ] **Step 6: Add deterministic optional plate association.**

Persist `plate` text on a traffic crossing when a compatible OCR observation is available. After a `PlateRead` insert, and after a crossing insert, run the same bounded matching query by camera, capture time, plate text, and spatial containment/overlap. Set `plate_read_id` only on a unique compatible match; leave it null on ambiguity. The crossing count must not depend on this association.

- [ ] **Step 7: Add metrics and run focused tests.**

Add per-camera counters for vehicle detector calls, detector errors, vehicle detections, crossings emitted, and duplicate crossings suppressed. Expose them through the existing diagnostics JSON without adding secrets.

```bash
SQLX_OFFLINE=true cargo test traffic_runtime traffic::persistence metrics -- --test-threads=1
```

- [ ] **Step 8: Commit the runtime integration.**

```bash
git add backend/src/traffic backend/src/lpr/system.rs backend/src/lpr/services/db.rs backend/src/main.rs backend/src/state.rs backend/src/metrics.rs
git commit -m "feat(traffic): count vehicle crossings in the frame worker"
```

---

### Task 5: Add traffic API, authorization, deletion safety, and backup coverage

**Files:**
- Create: `backend/src/handlers/traffic.rs`
- Modify: `backend/src/handlers/mod.rs`
- Modify: `backend/src/router.rs`
- Modify: `backend/src/handlers/cameras.rs`
- Create: `tools/test_traffic_counting.py`

**Interfaces:**

- `GET /api/traffic/summary?from=&to=&camera_id=` returns current balance, opening balance, corrections, entries/exits, per-camera totals, and vehicle-class totals.
- `GET /api/traffic/crossings?from=&to=&camera_id=&limit=&offset=` returns recent crossing rows with `Tanpa plat` represented as `null`/empty plate, never a fabricated value.
- `POST /api/traffic/adjustments` accepts `{ "amount": 12, "kind": "opening_balance|correction", "reason": "...", "effective_at": "..." }`; only Admin can call it and reason is required.
- The summary current balance uses all crossings after the opening-balance effective time; selected-period entry/exit totals use only the requested period.

- [ ] **Step 1: Write handler and authorization tests first.**

Cover Viewer/Operator/Admin reads, Viewer/Operator rejection for camera config and adjustments, invalid date ranges, invalid camera IDs, signed corrections, and the last response containing no RTSP credentials or password data.

- [ ] **Step 2: Run focused handler tests and confirm failure.**

```bash
SQLX_OFFLINE=true cargo test traffic_handler traffic_permissions -- --test-threads=1
```

- [ ] **Step 3: Implement summary/crossing queries and response DTOs.**

Keep aggregation in SQL or a small domain helper with explicit UTC timestamps. Do not mutate crossing rows to apply corrections. Add utoipa annotations so `/api-docs/openapi.json` includes the new routes and DTOs.

- [ ] **Step 4: Register routes in the correct role groups.**

Put summary/crossing GET routes in `viewer_routes`. Put adjustment POST in `admin_routes`. Keep camera create/update/delete in the existing admin group. No frontend-only authorization is accepted.

- [ ] **Step 5: Make camera deletion preserve traffic history.**

Before deleting a camera, set both `plate_reads.camera_id` and `traffic_crossings.camera_id` to NULL in the same transaction. Do not delete traffic crossings or balance adjustments.

- [ ] **Step 6: Add API acceptance coverage.**

`tools/test_traffic_counting.py` creates disposable users with the existing bcrypt/JWT recipe, verifies the three roles, creates a traffic-configured camera payload against a disposable RTSP test route or direct DB fixture, exercises summaries and adjustment permissions, and removes all `uji_%` users and fixtures in `finally` blocks. It must not enable custom actions or send real notifications.

- [ ] **Step 7: Run tests and commit.**

```bash
SQLX_OFFLINE=true cargo test traffic_handler traffic_permissions -- --test-threads=1
python tools/test_traffic_counting.py
git add backend/src/handlers backend/src/router.rs tools/test_traffic_counting.py
git commit -m "feat(traffic): expose counting summaries and adjustments"
```

---

### Task 6: Add camera line configuration and the Traffic dashboard

**Files:**
- Create: `frontend/src/components/settings/CountLinePicker.tsx`
- Create: `frontend/src/components/TrafficView.tsx`
- Create: `frontend/lib/traffic.ts`
- Create: `frontend/lib/traffic-utils.ts`
- Create: `frontend/lib/traffic-utils.test.ts`
- Modify: `frontend/lib/cameras.ts`
- Modify: `frontend/src/components/settings/CamerasSettings.tsx`
- Modify: `frontend/src/App.tsx`

**Interfaces:**

```ts
export type TrafficMode = 'plate' | 'count' | 'both';
export type TrafficDirection = 'entry' | 'exit';
export type CountLine = [number, number, number, number];

export function parseCountLine(value: string | null | undefined): CountLine | null;
export function formatCountLine(line: CountLine): string;
```

- [ ] **Step 1: Write frontend utility and role-visibility tests first.**

Cover valid/invalid line parsing, round-trip formatting, endpoint bounds, and that the Traffic tab is shown to Viewer/Operator/Admin while balance-adjustment controls are shown only to Admin.

- [ ] **Step 2: Run focused tests and confirm failure.**

```bash
cd frontend
npx vitest run lib/traffic-utils.test.ts
```

- [ ] **Step 3: Extend the camera API types and form.**

Add `traffic_mode`, `traffic_direction`, and `count_line` to `frontend/lib/cameras.ts` and `CamerasSettings.tsx`. Default new cameras to `plate`. Show direction and line controls only for `count`/`both`; preserve existing saved values when temporarily switching to `plate`. Submit the fields to the existing camera create/update endpoints.

- [ ] **Step 4: Implement `CountLinePicker`.**

Reuse the existing `camerasApi.frame` source and normalized pointer-coordinate pattern from `RoiPicker`. Provide exactly two draggable endpoints, draw the line and direction label, support “Ambil frame baru” and reset, and keep the component independent from ROI/exclude-zone behavior. Add accessible labels and pointer/touch support.

- [ ] **Step 5: Implement the Traffic view.**

Use `frontend/lib/traffic.ts` with Axios/TanStack Query and a five-second refresh. Display current balance, opening balance, corrections, selected-period entry/exit totals, per-camera totals, vehicle-class totals, and recent crossings. Render missing plate as `Tanpa plat`. Add Admin-only forms for opening balance/correction with required reason and explicit confirmation. Use polling rather than adding traffic messages to the shared WebSocket in the first version, so Display Keys do not receive dashboard-only traffic data.

- [ ] **Step 6: Add the Traffic tab to `App.tsx`.**

Make it visible to all authenticated dashboard roles. Keep Settings Admin-only. Update responsive tab column counts without breaking existing Character Review, Diagnostics, and Settings visibility.

- [ ] **Step 7: Run frontend tests/build/lint and commit.**

```bash
cd frontend
npx vitest run lib/traffic-utils.test.ts
npm run build
npm run lint
git add lib src
git commit -m "feat(ui): add traffic counter configuration and dashboard"
```

---

### Task 7: Full verification, backup acceptance, and local deployment

**Files:**
- Modify: `docs/SPRINT_STATUS.md` or the project status document used for completed features
- Modify: `README.md` to add the Traffic view and camera counting modes to the feature list
- No production model/profile setting changes are allowed in this task unless the benchmark gate passes.

- [ ] **Step 1: Run all frontend tests and checks.**

```bash
cd frontend
npx vitest run
npm run build
npm run lint
```

Treat only pre-existing warnings as warnings; TypeScript/build errors are blockers.

- [ ] **Step 2: Run the full Rust suite serially in Docker.**

Use the repository's documented Docker command with `SQLX_OFFLINE=true cargo test --locked`; do not run ONNX tests in parallel because the prior parallel run had an intermittent ORT segfault.

- [ ] **Step 3: Run API acceptance and model benchmark again.**

Verify:

- plate-only camera does not load or call NanoDet;
- count-only camera counts a crossing without a plate and does not call plate OCR;
- both mode persists the crossing when OCR fails and links a unique OCR read when available;
- Viewer cannot mutate camera counting or balance;
- camera deletion preserves crossing rows with `camera_id = NULL`;
- balance equals opening balance plus entries minus exits plus corrections;
- model p95 remains within the benchmark gate.

- [ ] **Step 4: Run disposable-volume backup/restore acceptance.**

Create a configuration backup containing camera traffic fields and balance adjustments, restore it into an empty disposable database, and assert the mode, direction, line, opening balance, and corrections round-trip. Confirm version-1/2 configuration backups restore with all cameras defaulted to `plate`.

- [ ] **Step 5: Build and recreate local services.**

From the repository root:

```bash
docker compose build backend frontend
docker compose up -d backend frontend
docker compose restart frontend
curl -s -o /dev/null -w "%{http_code}\n" http://localhost:8888/api/health
```

The backend must be recreated, not merely restarted, so the migration and bundled model are used. Frontend must be restarted after backend recreation so nginx resolves the backend service again.

- [ ] **Step 6: Perform the manual desktop/mobile walkthrough.**

Check Admin camera setup, line dragging, switching between modes, Viewer read-only access, Operator read access, traffic table mobile layout, no-plate labels, balance correction confirmation, and a live crossing on one entry/exit camera. Keep custom actions disabled during synthetic tests.

- [ ] **Step 7: Record verification evidence and commit documentation.**

```bash
git add README.md docs/SPRINT_STATUS.md
git commit -m "docs: verify traffic counting rollout"
git status --short
```

Expected final state: clean worktree, model benchmark artifact recorded, all tests passing, and no existing OCR model override changed by this feature.
