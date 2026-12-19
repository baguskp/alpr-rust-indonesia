# Local OCR Trainer Launcher Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a Windows Go launcher that selects a training device, starts the existing local OCR trainer, opens its status page, and keeps ONNX installation compatible with the current ALPR flow.

**Architecture:** A small Go executable launches the existing Python `trainer_server.py`; it does not reimplement PaddleOCR. Device detection is advisory and sets the selected training environment. The existing trainer HTTP service and authenticated backend install endpoint remain the source of truth.

**Tech Stack:** Go, Python/PaddleOCR, PowerShell, existing Rust/Axum trainer API, React/Vite settings page.

**Spec:** `docs/superpowers/specs/2026-12-19-local-ocr-trainer-launcher-design.md`

## Global Constraints

- Do not bundle Python, PaddleOCR, CUDA, ROCm, credentials, or runtime artifacts into the EXE.
- NVIDIA CUDA is the supported PaddleOCR GPU path; AMD Windows must not be falsely reported as supported training GPU.
- Keep ONNX validation, install, rollback, and backend restart behavior unchanged.
- Bind the local trainer to localhost by default.

---

### Task 1: Add launcher command and device detection

**Files:**
- Create: `tools/ocr_train/launcher/main.go`
- Create: `tools/ocr_train/launcher/README.md`
- Test: `tools/ocr_train/launcher/main_test.go`

**Interfaces:**
- Produces a Windows executable with `go build -o trainer.exe .`.
- Accepts `--device cpu|cuda|rocm` and `--workdir`, with interactive selection when omitted.
- Launches the configured Python trainer command and opens `http://127.0.0.1:8890`.

- [ ] Write tests for device selection parsing and unsupported AMD/Windows messaging.
- [ ] Run `go test ./...` and verify the tests fail before implementation.
- [ ] Implement minimal launcher process startup, device detection, browser opening, and clean shutdown.
- [ ] Run `go test ./...` and `GOOS=windows GOARCH=amd64 go build -o trainer.exe .`.
- [ ] Verify no credentials or runtime output is produced in the repository.

### Task 2: Pass device choice to the trainer

**Files:**
- Modify: `tools/ocr_train/trainer_server.py`
- Modify: `tools/ocr_train/launcher/main.go`
- Test: `tools/ocr_train/test_trainer_server.py`

**Interfaces:**
- `trainer_server.py` exposes selected device in `/status` as `device` and `device_supported`.
- Launcher passes `TRAINER_DEVICE` and starts the existing service unchanged for CPU/CUDA.

- [ ] Add failing status/device tests using the existing trainer status helpers.
- [ ] Run the targeted tests and confirm failure.
- [ ] Add explicit device metadata and safe CPU fallback; do not force unsupported AMD Paddle GPU.
- [ ] Run targeted tests and Python syntax checks.

### Task 3: Make trainer pack build the launcher

**Files:**
- Modify: `tools/ocr_train/build_trainer_pack.py`
- Modify: `tools/ocr_train/pack/README.md`
- Create: `tools/ocr_train/pack/scripts/build_trainer_exe.ps1`

**Interfaces:**
- Trainer pack contains launcher source/build instructions, not a compiled runtime artifact unless explicitly built by the pack command.
- PowerShell build script emits `trainer.exe` into a local output directory.

- [ ] Add a pack test that checks launcher source and build script are included.
- [ ] Run the pack test and verify failure before adding files.
- [ ] Add the launcher files and documentation.
- [ ] Build the trainer pack and inspect its file list for credentials/artifacts.

### Task 4: Verify end-to-end operation

**Files:**
- Modify: `docs/TRAIN_OCR.md`
- Test: `tools/ocr_train/test_local_trainer_launcher.py`

- [ ] Add a smoke test for launcher help, status URL, and CPU command construction.
- [ ] Run the smoke test.
- [ ] Build `trainer.exe` on Windows and start it in CPU/no-autostart mode.
- [ ] Confirm browser/status page, start/stop status, ONNX export, and backend install/rollback with a test model.
- [ ] Run frontend/backend builds, `git diff --check`, inspect `git status`, then commit and push only after all checks pass.
