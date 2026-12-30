# Traffic Counting by Camera Crossing

## Status

Draft design for review. No runtime or database implementation is included in this document.

## Goal

Extend VISTA ALPR so a camera can serve one of three functions:

- `plate`: record license-plate reads using the existing ALPR pipeline;
- `count`: count vehicle crossings without requiring a readable plate;
- `both`: count every vehicle crossing and attach a plate read when OCR succeeds.

Counting cameras are fixed to one traffic direction: `entry` or `exit`. Each counting camera has exactly one configured line. A crossing event is counted for motorcycles, cars, trucks, and buses regardless of plate readability.

The system must also report:

- total entries and exits for a selected period;
- the estimated number of vehicles currently inside the area;
- an opening balance and auditable Admin corrections.

## Scope and non-goals

### In scope

- Per-camera function, direction, and one crossing line;
- lightweight vehicle detection and tracking for counting;
- immutable crossing events, including events without plates;
- optional association between a crossing and a `PlateRead` in `both` mode;
- period summaries and traffic balance;
- opening-balance and manual-correction ledger;
- role-aware read/configuration permissions;
- CPU/resource metrics and a benchmark gate for the vehicle model.

### Not in scope

- Automatic identity matching between an entry event and a later exit event;
- per-vehicle occupancy identity when a plate is missing or unreadable;
- multiple lines or lanes per camera;
- automatic camera direction inference;
- replacing or retraining the existing plate detector or OCR model;
- counting people, bicycles, or non-vehicle objects.

The traffic balance is therefore an estimate: anonymous crossings still affect the balance, but cannot be paired to an individual vehicle.

## Domain model

- **Camera function**: `plate`, `count`, or `both`.
- **Traffic direction**: the fixed semantic direction for a counting camera, `entry` or `exit`.
- **Count line**: one line represented by two normalized frame points `(x1, y1)` and `(x2, y2)`.
- **Vehicle crossing**: a tracked vehicle moving across the count line. It is counted even if no plate is detected.
- **Traffic crossing**: the persisted operational event created by a vehicle crossing. It may reference a `PlateRead`, but it is not a `PlateRead`.
- **Traffic balance**: `opening balance + entries - exits + corrections`.
- **Opening balance**: the known count at the moment counting starts.
- **Balance correction**: a signed, auditable Admin adjustment used to reconcile the estimated balance.

## Recommended architecture

### Keep ALPR and counting detectors separate

The current Rust detector filters for license-plate detections (`class_id == 0`) and the current tracker tracks those plate boxes. It cannot count a vehicle whose plate is absent, hidden, or unreadable.

Add an optional lightweight `vehicle_detector.onnx` rather than changing the existing ALPR detector:

| Camera function | Vehicle detector | Plate detector | OCR |
|---|---:|---:|---:|
| `plate` | no | yes | yes |
| `count` | yes | no | no |
| `both` | yes | yes | yes |

The vehicle model must cover the four supported classes: motorcycle, car, truck, and bus. The initial benchmark candidate is OpenCV Zoo NanoDet Plus 1.5x 416 (`object_detection_nanodet_2022nov.onnx`, Apache 2.0), but it is not a production model until the local CCTV benchmark passes. No unbenchmarked model is deployed.

The vehicle detector is loaded only when at least one enabled camera uses `count` or `both`. One shared model session is used across counting cameras. Count inference runs at a low fixed cadence, initially targeting 1 FPS, on a downscaled camera frame. It does not reuse or alter the ALPR plate ROI. Plate-only cameras retain their current behavior and do not pay the vehicle-detector cost.

### Crossing detection

1. Run the vehicle detector for a counting camera frame.
2. Track vehicle bounding boxes over successive count frames.
3. Use the bottom-center point of each vehicle box for line-side calculation.
4. When a track changes from one side of the line to the other, emit one crossing event for that track lifecycle.
5. Keep the crossing armed state until the track leaves/reacquires, preventing repeated counts while the same vehicle remains at the line.
6. Apply the camera's fixed direction to the event (`entry` or `exit`); the system does not infer or override the configured direction.
7. In `both` mode, associate the nearest temporally/spatially compatible plate read when available. Failure to associate a plate never suppresses the crossing event.

The line is a counting rule only. It must not change the existing ALPR ROI, evidence crop, OCR, or History behavior.

### Persistence

Add a traffic crossing event store containing at least:

- crossing ID;
- camera ID;
- occurred-at timestamp;
- configured direction;
- vehicle class;
- detector confidence;
- optional `plate_read_id` and normalized plate;
- optional crossing evidence path;
- creation timestamp.

Track IDs are runtime correlation values, not permanent vehicle identity. Evidence for a crossing must not overwrite `plate_crop_original` or other immutable ALPR evidence.

Add an append-only balance adjustment store containing:

- signed adjustment amount;
- reason/type (`opening_balance` or `correction`);
- optional note;
- actor User ID;
- timestamp.

The displayed balance is calculated from crossing events and adjustments rather than by mutating historical crossing rows. The opening balance is the baseline for the area and becomes effective at its recorded time. A selected-period report counts only crossings in that period; the current balance includes all crossings after the opening-balance time and all later corrections.

## API and UI

### Camera settings

Admin-only camera settings add:

- Function: Plate / Count / Both;
- Direction: Entry / Exit, required for Count and Both;
- Count line editor with exactly two draggable points.

The line editor stores normalized coordinates so it remains valid across stream resolutions. The camera preview should show the line and direction without changing the existing ALPR ROI overlay semantics.

A camera configured for Count or Both without a valid vehicle model must report a visible counting error and must not silently fall back to plate detections as vehicle counts.

### Traffic view

Add a read-only Traffic view for Admin, Operator, and Viewer with:

- current balance;
- entries and exits for today and a selected period;
- per-camera totals;
- vehicle-class totals;
- recent crossing events, including `Tanpa plat` when no plate is available.

Use the existing realtime channel for new crossing notifications when practical; summary queries remain authoritative.

Admin-only controls provide:

- set opening balance;
- add a signed balance correction with a required reason;
- view the correction audit trail.

### API boundaries

The exact route names may follow existing router conventions, but the boundary is:

- Viewer/Operator/Admin: read traffic summaries and crossing history;
- Admin: configure camera counting and write opening-balance/correction entries;
- backend enforcement is authoritative; frontend hiding is only presentation.

## Resource and safety constraints

- Count-only cameras must not initialize plate OCR.
- Plate-only cameras must not initialize the vehicle detector.
- The vehicle model is shared rather than loaded per camera.
- Count inference is bounded by a low FPS setting and existing queue/backpressure patterns.
- Metrics expose vehicle-detector latency, queue depth, crossing events, and suppressed duplicates per camera.
- If the vehicle detector fails, counting is marked unavailable/degraded; no fabricated counts are emitted.
- The candidate vehicle model must pass a representative CPU benchmark for detection quality, crossing accuracy, and p95 latency before production selection.

## Roles

- **Admin** configures camera function/direction/line, sets the opening balance, makes balance corrections, and sees all traffic data.
- **Operator** sees traffic data and crossing history as part of daily operations.
- **Viewer** sees traffic data read-only.

No per-camera permissions are introduced in this feature.

## Acceptance criteria

1. A `plate` camera behaves exactly as before and does not load the vehicle detector.
2. A `count` camera counts a motorcycle, car, truck, or bus crossing the line without a readable plate.
3. A `both` camera persists the crossing even when OCR fails and links a `PlateRead` when OCR succeeds.
4. One tracked vehicle produces at most one crossing event per track lifecycle.
5. Entries and exits aggregate correctly by period, camera, and vehicle class.
6. The balance equals opening balance plus entries minus exits plus signed corrections.
7. Crossing events remain available after a related camera is disabled or a plate read is unverifiable.
8. Viewers cannot change camera counting settings or balance corrections through direct API calls.
9. Count-only operation does not invoke plate OCR; plate-only operation does not invoke vehicle detection.
10. The vehicle model is not selectable for production until its benchmark gate passes.

## Rollout

The default for all existing cameras remains `plate`. Counting is opt-in per camera. The vehicle detector artifact is staged and benchmarked independently, then enabled only for cameras explicitly configured as Count or Both.
