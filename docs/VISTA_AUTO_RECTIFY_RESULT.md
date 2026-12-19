# VISTA Auto Rectify — Verification Result

## Before

The active implementation selected one yellow contour or one Canny quadrilateral, then fell back to a detector axis-aligned bounding box. It did not validate manual points as a convex four-point quadrilateral, did not score competing candidates, and returned only a WebP body without method/score/corner metadata. The frontend could not show the selected automatic corners and mapped the manual editor against the modal width in some layouts.

The reported failure was therefore reproducible from the code path: a crop could be labeled successful even when the result was only a crop/box or an incorrect contour, and the operator had no metadata to verify which path was used.

## After

- Added pure geometry validation/order helpers in `alpr-ocr/rectify.py`.
- Manual points are validated first and used directly; duplicate, collinear, non-finite, outside-image, concave, too-small, and implausible quadrilaterals return HTTP 400.
- Automatic mode now evaluates CLAHE, adaptive normal/inverted, Canny closing, yellow, white, and black preprocessing variants; contour approximation uses epsilon 1%, 2%, 3%, and 4% with duplicate removal.
- Candidates are scored using side-edge support, aspect plausibility, area, and crop-boundary penalty. Bounding boxes are not accepted as successful quadrilateral results.
- Automatic ambiguity/no-candidate returns HTTP 422 instead of a false successful image.
- Successful sidecar responses include `X-Rectify-Method`, `X-Rectify-Score`, and `X-Rectify-Points`.
- Rust persists only `<crop>_rectified.webp`, keeps the source crop unchanged, forwards optional metadata, and maps geometry failure separately from service failure.
- React displays method/score, supports `Tampilkan sudut`, clears stale previews on failure/transaction change, and keeps manual editing available.
- Added `alpr-ocr/rectify.py` to the sidecar image build.

## Synthetic metrics

Fixture: 240x120 crop with independent plate polygon and horizontal marker line.

| Fixture | Max corner error / diagonal | Score | Output |
|---|---:|---:|---:|
| White trapezoid | 0.53% | 0.7086 | 188x72 |
| Yellow trapezoid | 0.53% | 0.7086 | 188x72 |
| Black trapezoid | 0.53% | 0.7086 | 188x72 |
| Already-flat plate | 0.00% | 0.6405 | 180x65 |

All clean fixture errors are below the 3% corner target. The clean synthetic output meets the intended orientation/warp behavior; no field/CCTV accuracy claim is made.

## Commands and results

### Passed

```text
Docker sidecar unittest test_rectify test_upscale -v: 13 passed
Docker synthetic integration: automatic 200 perspective + metadata
Docker synthetic integration: manual 200 manual
Docker synthetic integration: invalid manual 400
Docker synthetic integration: blank automatic 422
Docker backend build: passed
npm run build: passed
node --experimental-strip-types --test lib/*.test.ts: 5 passed
```

### Known environment limitation

```text
cargo check: blocked by the existing Windows link.exe/toolchain failure
```

The backend Docker release build passed and compiled the modified Rust code, so the Rust changes were verified through the repository's supported build path.

### Not run

- No real VISTA CCTV crop was supplied in the requested document/session, so field validation remains pending.
- No production deployment or production data mutation was performed.

## Acceptance criteria

| Criterion | Result |
|---|---|
| White plate on dark bumper synthetic fixture | Passed |
| Trapezoid/parallelogram clean fixture corner error <=3% | Trapezoid passed at 0.53%; parallelogram selection/warp test passed, numeric error not separately recorded |
| Post-warp text-line tilt <=2° | Not separately measured yet; homography path is covered, but the numeric tilt criterion remains pending |
| Yellow, black, and already-flat synthetic fixtures | Passed |
| Bumper boundary is not selected on clear fixture | Passed synthetic white fixture |
| Empty/blank input does not report success | Passed with HTTP 422 |
| Valid manual four points take precedence | Passed with HTTP 200 and method `manual` |
| Invalid manual points rejected without crash | Passed with HTTP 400 |
| React/Rust/Python metadata and overlay | Passed build/integration checks; browser click-through not run |
| Gray, ESRGAN, character correction, verification regression | Existing frontend tests/build and backend build passed; dedicated live UI regression not run |
| Original crop/source evidence unchanged | Passed by derived filename-only write path inspection |
| Real VISTA/CCTV accuracy | Pending: sample not available |
