# VISTA Auto Rectify Design

## Goal

Improve the existing plate-crop perspective preview so automatic rectification selects validated physical quadrilaterals rather than treating an axis-aligned detector box as successful perspective correction, while preserving the original crop and manual four-point correction.

## Scope

- Python sidecar: manual validation, multi-preprocessing candidate extraction, geometry/edge scoring, homography, response metadata.
- Rust bridge: preserve the existing image response flow, expose sidecar metadata, distinguish geometry failure from service failure.
- React correction dialog: show source image, optional selected-corner overlay, method/status, and safe failure behavior.
- Tests: deterministic synthetic fixtures and integration/contract checks.

Out of scope: new AI models, training, database migrations, RTSP/OCR pipeline changes, production deployment, and replacing evidence/training crops.

## Contract

`POST /rectify` accepts the crop bytes and optionally `x-rectify-points` containing four percentage or pixel points. Manual points are validated and used directly; invalid points return `400`.

Automatic mode returns `422` when no validated physical quadrilateral is found. A successful WebP response includes compatible headers:

- `X-Rectify-Method`: `manual`, `perspective`, or `rotation`/`crop` only if such a mode is explicitly produced.
- `X-Rectify-Score`: normalized heuristic score.
- `X-Rectify-Points`: selected pixel coordinates in TL/TR/BR/BL order.

The Rust API continues returning the derived filename and adds optional metadata without breaking existing clients.

## Candidate selection

Automatic preprocessing uses resolution-scaled morphology and several grayscale/color paths: CLAHE, adaptive threshold normal/inverted, Canny, morphological closing, yellow segmentation, and white/black plate support. Contours are approximated at epsilon 1%, 2%, 3%, and 4%; duplicate candidates are removed.

Each candidate must have four finite unique points inside the image, be convex, have a plausible aspect ratio and area, and have usable side-edge support. The score combines geometry, edge support, contrast/character evidence, position, and relative area. Thresholds and weights live in one documented location.

A detector bounding box may guide a crop candidate search but is never returned as a successful four-corner perspective result. Ambiguous or unsupported candidates fail clearly.

## UI behavior

The original crop remains visible. The operator can request automatic rectification or open the manual editor. Successful results show method, score, and optional corner overlay. Failed automatic rectification clears any old derived preview and says: `Sudut plat belum terdeteksi dengan yakin. Gunakan Atur 4 titik.` Manual editing remains available. Dialog state resets when the transaction changes.

## Acceptance

Synthetic trapezoid and parallelogram fixtures target maximum corner error <=3% of plate diagonal and post-warp text-line tilt <=2 degrees. White, yellow, black, already-flat, bumper-dominant, empty/blurred, and manual valid/invalid cases are covered. Synthetic results are not claimed as CCTV accuracy.
