#!/usr/bin/env python3
"""Fine-tune detektor plat dari checkpoint YOLO lalu export ONNX end2end.

Butuh ultralytics (pip install ultralytics). Contoh:

    python tools/train_plate.py --data dataset/data.yaml --epochs 50 --imgsz 640

Output:
  runs/detect/train*/weights/best.pt
  <best>.onnx (imgsz 640, opset 12; legacy YOLO adds NMS, YOLO26 uses native end-to-end output)

Setelah itu:
  python tools/check_model.py <best.onnx>
  taruh best.onnx di backend/models/, lalu set env PLATE_DETECTOR_MODEL
"""

import argparse
from pathlib import Path


def export_options(imgsz: int, end_to_end: bool = False) -> dict[str, object]:
    options: dict[str, object] = {"format": "onnx", "imgsz": imgsz, "opset": 12}
    if not end_to_end:
        options["nms"] = True
    return options


def main(argv: list[str] | None = None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", required=True)
    ap.add_argument("--model", default="yolo11n.pt", help="checkpoint awal")
    ap.add_argument("--epochs", type=int, default=50)
    ap.add_argument("--imgsz", type=int, default=640)
    ap.add_argument("--batch", type=int, default=8)
    ap.add_argument("--device", default="cpu", help="cpu | 0 (gpu)")
    ap.add_argument("--project", default="runs/detect", help="external output directory for checkpoints and exports")
    ap.add_argument(
        "--end2end",
        action="store_true",
        help="export a native end-to-end detector such as YOLO26 without the unsupported nms option",
    )
    args = ap.parse_args(argv)

    from ultralytics import YOLO  # import di dalam supaya --help tetap jalan

    model = YOLO(args.model)
    result = model.train(
        data=args.data,
        epochs=args.epochs,
        imgsz=args.imgsz,
        batch=args.batch,
        device=args.device,
        project=args.project,
        exist_ok=True,
        patience=20,
    )

    best = Path(result.save_dir) / "weights" / "best.pt"
    print(f"best.pt: {best}")

    onnx_path = YOLO(str(best)).export(**export_options(args.imgsz, end_to_end=args.end2end))
    print(f"onnx  : {onnx_path}")
    print("Offline benchmark only; keep candidate artifacts outside the active model directory:")
    print(f"  python tools/check_model.py {onnx_path}")
    print("  pass the artifact path to --detector-model in the one-shot benchmark")


if __name__ == "__main__":
    main()
