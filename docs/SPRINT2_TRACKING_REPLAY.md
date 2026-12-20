# Sprint 2: Frame Selection, Tracking, and Replay Harness

> **Status:** selected implementation slice complete; full Sprint 2 specification still has
> gaps. Field acceptance also awaits a labeled RTSP replay and ground truth. No numeric
> field-accuracy claim is made.

## Scope

This increment improves three bounded runtime behaviors without replacing a production
model:

- plate batches and the standard multi-frame vote path carry a bounded crop-quality score and
  use it when selecting evidence;
- tracker matching assigns the highest-IoU pairs globally, instead of depending on detector
  output order;
- `tools/replay_acceptance.py` scores a labeled ground-truth/event replay.

Original evidence remains immutable. Quality is advisory and does not auto-correct a plate.
FastALPR candidates use their detector/OCR confidence as the fallback quality score because
the sidecar response does not expose the source crop.

## Acceptance criteria

- A higher-quality frame wins when plate support is tied or a vote is confirmed.
- Two overlapping tracks retain their IDs when detections arrive in an ambiguous order.
- Replay output includes capture, exact, duplicate, and false-positive rates.
- No field-accuracy claim is made without a labeled replay or field dataset.

## Verification

```bash
python -m unittest tools.test_replay_acceptance

docker run --rm tilapia-backend-builder \
  cargo test --bin alpr_backend lpr::batch::tests lpr::tracker::tests --no-default-features
```

The replay harness expects `camera_id,timestamp,plate,readable` for ground truth and
`camera_id,timestamp,plate` for events. Matching is limited to the configured time
window and camera, so an operator can inspect the input and output before using the
numbers for acceptance.
