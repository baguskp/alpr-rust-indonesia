# Sprint 1 Phase 0: baseline instrumentation

The backend diagnostics snapshot keeps the existing JSON/API shape and now exposes:

- empty OCR results (`ocr_empty`)
- rectification attempts, successes, geometry/service failures, and timeouts
- uncertain reads (`uncertain_reads`)
- the existing frame/OCR/voting/persistence funnel and latency rings

Counters are per camera and aggregated in `funnel`. Original evidence and stored history are unchanged.

## Capture a baseline

1. Open the authenticated diagnostics endpoint and save its JSON response as `diagnostics.json`.
2. Run:

```powershell
python tools/baseline_report.py diagnostics.json --out baseline.csv
```

The CSV has one `total` row, one row per camera, and bounded `engine_model` rows. Engine/model values are dimensions (`engine`, `ocr_model`) rather than metric-name labels, preventing unbounded metric cardinality. Keep the CSV with the replay name, date, camera configuration, and model versions.

## Comparison

Run the same command after a change and compare the same replay and camera set. Report at least:

- frame drop and processing rates
- OCR attempted, empty, accepted, confidence-rejected, and normalization-rejected counts
- rectification success/failure/timeout rates
- uncertain, voting, duplicate suppression, and persistence counts
- queue and inference latency (`avg`, `p95`, `max`)

Field RTSP replay and a labeled dataset are not available in this workspace, so this phase does not claim an accuracy improvement. Numeric before/after reliability measurements require that replay and must remain separate from operator-verified production history.
