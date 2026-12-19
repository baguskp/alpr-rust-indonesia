# Local OCR Trainer Launcher Design

## Goal
Provide a Windows `trainer.exe` launcher that lets an operator choose a supported training device, starts the existing local Python trainer, opens its status page, exports ONNX, and installs the verified model into ALPR.

## Scope
- Go launcher for Windows.
- Reuse `tools/ocr_train/trainer_server.py` and existing backend trainer API.
- Detect CPU, NVIDIA/CUDA, and AMD/ROCm availability without claiming unsupported GPU training.
- Open the local trainer status page in the default browser.
- Keep model installation and backend restart through existing authenticated endpoints.

## Decisions
- The EXE does not bundle Python, PaddleOCR, CUDA, or ROCm; the trainer pack setup installs them locally.
- NVIDIA CUDA is the supported GPU path for PaddleOCR training.
- AMD Windows is reported as GPU inference-capable but Paddle training falls back to CPU unless a compatible ROCm environment is explicitly detected.
- No credentials are embedded in the EXE. The trainer binds to localhost by default and uses the existing trainer token when configured.
- Existing ONNX validation, installation, rollback, and backend restart remain authoritative.

## Acceptance Criteria
- Double-clicking the launcher starts or reuses the local trainer and opens `http://127.0.0.1:8890`.
- The launcher presents CPU and detected GPU choices with an explicit compatibility warning.
- Device selection is passed to the trainer through environment/config without changing the backend API.
- Status, start/stop, export, and install remain usable from the existing dashboard.
- A documented build produces `trainer.exe` and a smoke test verifies the executable can launch the trainer command and status endpoint.
- No runtime artifacts or credentials are committed.
