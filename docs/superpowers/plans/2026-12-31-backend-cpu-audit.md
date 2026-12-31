# Backend CPU Audit and Optimization

**Goal:** reduce recurring local backend CPU, memory, and thread pressure while keeping plate,
traffic, evidence, review, and API behavior available.

**Scope:** local Docker only; production was not touched. No camera FPS, detector/OCR thresholds,
voting, snapshot/evidence, database configuration, or public API semantics were changed.

## Implemented

- [x] Bounded CPU-only ONNX Runtime sessions: `ORT_INTRA_THREADS=2`, `ORT_INTER_THREADS=1`,
  intra/inter-op spinning disabled, documented in `.env.example` and `docker-compose.yml`.
- [x] Deterministic RTSP teardown: drop the bus stream before stopping, clear appsink callbacks,
  wait for `Null`, then release the pipeline. Shared I420 conversion and bounded leaky queues are
  retained. `drop-on-latency` was tested and removed after it caused RTP NAL errors and frame loss.
- [x] Plate detector input no longer pads every ROI to a 640x640 square. Dynamic-shape models use
  stride-aligned rectangular input at the same scale; extreme ROIs fall back to square, and
  static-shape models always keep the original square path.
- [x] Plate preprocessing removes redundant full-frame and ROI copies: crop rows directly into an
  ROI RGB buffer, borrow it through `fast_image_resize::ImageRef`, and fill the NCHW tensor
  directly.
- [x] Traffic counting removes a second `DynamicImage` clone and full-frame copies on throttled
  frames; count-only cameras pass the GStreamer buffer slice directly to the runtime.
- [x] Bundled NanoDet model cleaned by removing 158 initializers from `graph.input` so ORT can
  constant-fold. Outputs matched the original within `~2e-6` max absolute difference and the
  Python CPU benchmark was ~18% faster.
- [x] Dynamic OCR width was tested and rejected: it truncated plate text (0% exact on the
  benchmark). OCR preprocessing/model behavior is unchanged.

## Verification

- [x] `SQLX_OFFLINE=true cargo test --locked -- --test-threads=1` in Docker: **229 passed**.
- [x] Focused modified Rust files formatted with `rustfmt`; `git diff --check` passed.
- [x] Full-frame benchmark (405 samples, detector SHA `14ae1adf4dae`, approved OCR SHA
  `85a00a179bdd`):
  - Baseline: E2E exact **70.9%**, CER **0.227**, coverage **79.3%**, E2E p95 **151 ms**
  - Final: E2E exact **72.8%**, CER **0.189**, coverage **83.0%**, E2E p95 **93 ms**
  - OCR exact unchanged at **89.1% / CER 0.019**
  - Net detector coverage: +20 gained, -5 lost borderline historical boxes at the dataset's 0.7
    cutoff; camera 38 remained exact via the square fallback.
- [x] Local runtime after final deploy: 6/6 cameras healthy, 0 frame drops, 0 reconnects; backend
  samples roughly **50–110% CPU** (mostly ~85–95% while cameras ramped; prior baseline
  **150–222%**), memory **~480–510 MiB** (prior **~5.3 GiB**), PIDs **166** (prior **~200**).
- [x] Recognition latency dropped: camera 1 ~49 → 25 ms, camera 4 ~49 → 28 ms, camera 39
  ~94 → 45 ms, camera 38 ~49 → 42 ms (square fallback). Traffic preprocess ~10.6 → 8–9 ms.

## Residual Risks

- Software H.264 decode of six 1080p/20 fps camera streams remains a substantial CPU floor
  (~40%) that cannot be removed without changing source stream resolution/FPS or hardware.
- Cameras 1, 4, and 39 sometimes deliver below their configured 2 fps in the local camera/network
  setup; this is external to the backend inference pipeline.
- Rectangular detector input changes borderline confidence scores; it was kept because the
  full-frame benchmark improved, but false-positive precision cannot be measured from the
  positive-only historical dataset.
