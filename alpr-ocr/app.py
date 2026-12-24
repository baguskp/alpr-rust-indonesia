"""Sidecar FastALPR: deteksi + OCR plat lewat HTTP, dipakai backend Rust
saat LPR_ENGINE=fastalpr.

  POST /detect  body = JPEG bytes  -> {"plates":[{text, confidence, bbox, detection}]}
  GET  /health                     -> {"status":"ok", ...}

Model diunduh saat build image (lihat Dockerfile) supaya runtime tidak butuh internet.
"""

import json
import os

import cv2
import numpy as np
from fast_alpr import ALPR
from rectify import (
    candidate_is_safe,
    select_candidate,
    validate_points,
    warp_candidate,
    warped_quality_ok,
)
from fastapi import FastAPI, HTTPException, Request, Response

from upscale import MAX_INPUT_BYTES, get_upscaler, validate_image_bytes

DETECTOR_MODEL = os.getenv("DETECTOR_MODEL", "yolo-v9-t-384-license-plate-end2end")
OCR_MODEL = os.getenv("OCR_MODEL", "cct-xs-v2-global-model")
CONF_THRESH = float(os.getenv("CONF_THRESH", "0.25"))

alpr = ALPR(
    detector_model=DETECTOR_MODEL,
    detector_conf_thresh=CONF_THRESH,
    ocr_model=OCR_MODEL,
)

app = FastAPI(title="fastalpr-sidecar")


def _mean_confidence(value) -> float:
    if value is None:
        return 0.0
    if isinstance(value, (list, tuple, np.ndarray)):
        return float(np.mean(value)) if len(value) else 0.0
    return float(value)


@app.get("/health")
def health():
    return {"status": "ok", "detector": DETECTOR_MODEL, "ocr": OCR_MODEL, "conf": CONF_THRESH}


@app.get("/upscale/health")
def upscale_health():
    return {"status": "ok", "model": os.path.basename(os.getenv("ESRGAN_MODEL", ""))}


@app.post("/recognize")
async def recognize(request: Request):
    data = await request.body()
    if not data:
        return {"text": "", "confidence": 0.0, "char_confidence": []}

    img = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)
    if img is None:
        return {"text": "", "confidence": 0.0, "char_confidence": []}

    result = alpr.ocr.predict(img)
    if result is None:
        return {"text": "", "confidence": 0.0, "char_confidence": []}

    raw_confidence = result.confidence
    char_confidence = (
        [float(value) for value in raw_confidence]
        if isinstance(raw_confidence, (list, tuple, np.ndarray))
        else []
    )
    return {
        "text": result.text or "",
        "confidence": _mean_confidence(raw_confidence),
        "char_confidence": char_confidence,
    }


@app.post("/detect")
async def detect(request: Request):
    data = await request.body()
    if not data:
        return {"plates": []}

    img = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)
    if img is None:
        return {"plates": []}

    plates = []
    for result in alpr.predict(img):
        box = result.detection.bounding_box
        plates.append(
            {
                "text": result.ocr.text if result.ocr else "",
                "confidence": _mean_confidence(result.ocr.confidence if result.ocr else None),
                "detection": float(result.detection.confidence),
                "bbox": [float(box.x1), float(box.y1), float(box.x2), float(box.y2)],
            }
        )

    return {"plates": plates}


@app.post("/rectify")
async def rectify(request: Request):
    data = await request.body()
    if not data or len(data) > MAX_INPUT_BYTES:
        raise HTTPException(status_code=413, detail="Image is empty or too large")

    img = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)
    if img is None:
        raise HTTPException(status_code=400, detail="Invalid image")

    manual_header = request.headers.get("x-rectify-points")
    try:
        if manual_header:
            points = np.asarray(json.loads(manual_header), dtype=np.float32)
            if np.max(points) <= 100.0:
                points[:, 0] *= img.shape[1] / 100.0
                points[:, 1] *= img.shape[0] / 100.0
            ordered = validate_points(
                points,
                img.shape[1],
                img.shape[0],
                min_area_ratio=0.00002,
                max_side_ratio=30.0,
            )
            center = ordered.mean(axis=0)
            expanded = center + (ordered - center) * 1.06
            expanded[:, 0] = np.clip(expanded[:, 0], 0, img.shape[1] - 1)
            expanded[:, 1] = np.clip(expanded[:, 1], 0, img.shape[0] - 1)
            # Full-frame manual quads can be tiny relative to the whole image.
            warped, ordered, score = warp_candidate(
                img,
                expanded,
                min_area_ratio=0.00002,
                max_side_ratio=30.0,
            )
            method = "manual"
        else:
            selected = select_candidate(img)
            if selected is None:
                raise HTTPException(status_code=422, detail="Plate quadrilateral not found with confidence")
            if not candidate_is_safe(selected.points, img.shape[1], img.shape[0]):
                raise HTTPException(
                    status_code=422,
                    detail="Plate quadrilateral depends on the crop boundary",
                )
            warped, ordered, score = warp_candidate(img, selected.points)
            score = selected.score
            if not warped_quality_ok(warped):
                raise HTTPException(
                    status_code=422,
                    detail="Rectified crop quality is too low",
                )
            method = "perspective"
    except HTTPException:
        raise
    except (ValueError, TypeError, json.JSONDecodeError, OverflowError) as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc

    ok, encoded = cv2.imencode(".webp", warped, [cv2.IMWRITE_WEBP_QUALITY, 90])
    if not ok:
        raise HTTPException(status_code=503, detail="Failed to encode rectified image")
    headers = {
        "X-Rectify-Method": method,
        "X-Rectify-Score": f"{score:.4f}",
        "X-Rectify-Points": json.dumps(np.rint(ordered).astype(int).tolist(), separators=(",", ":")),
        "X-Rectify-Source-Width": str(img.shape[1]),
        "X-Rectify-Source-Height": str(img.shape[0]),
    }
    return Response(content=encoded.tobytes(), media_type="image/webp", headers=headers)


@app.post("/upscale")
async def upscale(request: Request):
    data = await request.body()
    if not data or len(data) > MAX_INPUT_BYTES:
        raise HTTPException(status_code=413, detail="Image is empty or too large")
    try:
        output = get_upscaler().enhance_bytes(data)
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    except Exception as exc:
        raise HTTPException(status_code=503, detail="Upscaler unavailable") from exc
    return Response(content=output, media_type="image/webp")
