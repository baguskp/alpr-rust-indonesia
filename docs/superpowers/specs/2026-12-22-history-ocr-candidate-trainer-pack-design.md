# History OCR Candidate Trainer Pack Design

**Status:** Approved for implementation
**Date:** 2026-12-22

## Goal

Make OCR candidate generation repeatable from a manually exported VISTA History ZIP on the GPU host, using one reusable trainer-pack ZIP and producing a separate, non-active candidate bundle.

## Current workflow and gaps

The History endpoint `GET /api/history/dataset-zip` exports `plate-dataset.zip` containing `dataset.csv` and `images/`. CSV fields are `file,label,plate_ocr,plate_raw,ocr_model,verification`; the endpoint exports verified/corrected labels and excludes uncertain `?` labels.

The trainer pack already contains PaddleOCR setup, `trainer_server.py`, and `export_onnx.py`; successful training through the service automatically exports ONNX. It also includes `build_colab_dataset.py`, but the ZIP builder omits the imported `split_dataset.py`, so that script is not self-contained in the current pack. The pack builder also silently includes `D:/Downloads/dataset_ocr.zip` when that file exists.

The History candidate work previously used deduplication/conflict filtering, a deterministic label-grouped train/validation/test split, synthetic train/validation data, PP-OCRv4 fine-tuning, ONNX export, and a separate Rust full-frame comparison. There is no tracked command that reproduces all of those preparation and packaging steps.

## Recommended V1 flow

1. The operator downloads `plate-dataset.zip` from History and runs one PowerShell command from the trainer pack, for example:

   ```powershell
   .\scripts\run_history_candidate.ps1 `
     -DatasetZip D:\Downloads\plate-dataset.zip `
     -WorkDir D:\alpr_ocr_work `
     -VenvDir D:\alpr_ocr_venv `
     -OutputDir D:\alpr_ocr_work\candidates
   ```

2. The command validates and prepares the dataset, runs PaddleOCR training with the existing PP-OCRv4 configuration, exports ONNX, performs strict validation and OCR-only holdout evaluation, then writes a candidate bundle ZIP.
3. The operator reviews the report and may manually stage the bundle later. Training, validation, and packaging never select a production model, write to the VISTA database, restart VISTA, or deploy a candidate.

The reusable `trainer_pack.zip` contains the scripts, dependencies, and instructions. It does not contain History crops or credentials. A candidate bundle ZIP is created as a separate output after each run. The pack builder may include a dataset only with an explicit `--dataset-zip` argument; the tracked default pack is generated without real History data.

## Dataset preparation

The preparation tool reads the ZIP entries directly and writes only sanitized files under its chosen work directory; it does not extract untrusted member paths. It rejects absolute/traversal paths, symlinks, duplicate archive paths, more than 5,000 image entries, any image over 16 MiB or 20 million decoded pixels, total uncompressed content over 512 MiB, unsupported/non-decodable images, missing labels, unapproved verification values, and labels containing uncertain characters.

For usable rows it:

- normalizes complete Indonesian plate labels;
- removes byte-identical duplicate crops with the same label;
- removes all copies of byte-identical crops whose labels conflict;
- groups labels into deterministic train/validation/test splits so one normalized plate cannot cross splits;
- records the seed, row counts, unique-label counts, rejected counts, and split counts in a report;
- adds 1,000 synthetic training samples and 200 synthetic validation samples by default; no synthetic samples enter test.

The History ZIP does not contain `passage_id`, so V1 prevents plate-label leakage but cannot prove passage-level isolation. The report must state this limitation. Split ratios target approximately 74% train, 12% validation, and 14% test; actual sample counts can differ because labels are kept together. The seed is explicit and recorded (default `20261222`).

Prepared output includes PaddleOCR train/validation label files, a separate real-only `test.csv` for scoring, and the 36-character no-space dictionary.

## Training, export, and validation

The one-command runner uses the existing host PaddleOCR environment and PP-OCRv4 training config (20 epochs). It invokes the existing `tools/train.py` and `export_onnx.py`; the interactive `trainer_server.py` remains available but the automated path does not need its HTTP service or any token. A nonzero training/export exit stops the flow and prevents a candidate bundle from being written. Initial setup still requires internet to install dependencies and fetch the pretrained checkpoint; later runs can reuse the prepared environment.

Validation is a hard gate, not a warning. The pack installs `opencv-python-headless` for the existing OCR benchmark helper, alongside its current NumPy/Pillow/ONNX Runtime requirements.

- the dictionary must contain the expected unique A-Z/0-9 characters;
- ONNX Runtime must load the file and run the expected `[N,3,48,320]` recognizer input;
- output must be CTC `[N,T,38]` for blank + 36 dictionary characters + space;
- the candidate must produce OCR-only metrics on the real held-out test crops using the existing OCR benchmark preprocessing.

The test set remains outside the candidate bundle. The report stores aggregate exact match, CER, sample counts, and p50/p95 latency, not plate strings or crop images.

V1 does not automate the Rust full-frame benchmark. History export ZIP contains crops but not full frames, ROI, or the evaluation manifest needed by the Rust benchmark. Full-frame detector/ALPR evaluation remains a separate gate before any production decision.

## Candidate bundle and pack contents

The output `candidate_<run-id>.zip` contains only:

- the ONNX and matching `charset_nospace.txt`;
- `manifest.json` with hashes, training configuration, seed, input counts, split counts, and tool versions;
- aggregate holdout metrics and a README with the limitations and explicit non-active status.

It contains no History images, raw labels, JWT, trainer token, or training logs. It is not copied to `/app/data/models` and cannot activate itself.

Update `tools/ocr_train/build_trainer_pack.py` to package the preparation, runner, finalizer/validation, benchmark helpers, and `split_dataset.py` required by the existing dataset builder. Change dataset inclusion to explicit opt-in, and regenerate the tracked `backend/assets/trainer_pack.zip` without a real dataset. Update the trainer-pack README and `docs/TRAIN_OCR.md` with the command and safe data handoff.

Update `docs/VISTA_OCR_CANDIDATE_2026-12-22.md` with the morning field observation. Mark the positive result as operator-reported, not an accuracy claim. The read-only check at 2026-12-22 07:20 WIB showed the candidate active and 21 reads attributed to it from 00:02:32 to 00:17:42: 6 `VERIFIED`, 7 `CORRECTED`, 6 `UNVERIFIABLE`, and 2 with no verification status. These counts are a small operational observation, not a benchmark; do not include plate strings.

## Security and operational constraints

- Input is a user-supplied ZIP and is treated as untrusted. Validate paths and image data before writing to the work directory.
- Keep the History ZIP outside the reusable trainer pack and Git. Do not embed credentials in scripts, ZIPs, command examples, or logs.
- Training uses the host GPU; do not request a GPU inside the Kiri Docker runtime.
- Do not modify active OCR settings, the production DB, snapshots, gates, or webhooks. Do not deploy or activate the generated model.
- Preserve explicit user control over later candidate staging and activation.

## Verification

Unit tests cover safe ZIP member handling, CSV/label validation, image decode failure, duplicate/conflict filtering, deterministic label-grouped split with no label leakage, strict ONNX contract validation, and candidate bundle contents. A pack-builder test confirms the default ZIP includes all required scripts and excludes `dataset_ocr.zip`; explicit dataset inclusion remains opt-in.

Run the Python OCR training-tool tests, Rust test suite (for existing benchmark compatibility), frontend build/lint for any UI changes, and `build_trainer_pack.py` against a temporary output. The final GPU training run is a manual smoke test; it must not activate or deploy the result. No new backend API or production migration is required.

## Alternatives considered

1. **Pull History directly from VISTA during training.** Rejected for V1 because it couples the trainer pack to production availability and requires transporting/handling an admin JWT. The manual ZIP is already supported and can be inspected before training.
2. **Keep manual data prep/training and only document it.** Rejected because the current process is not fully reproducible, the pack omits a runtime import, and duplicate/conflicting labels and a held-out test need repeatable handling.
3. **Recommended: manual History ZIP input, local one-command training/export/validation, and a separate non-active candidate bundle.** This keeps personal data and credentials out of the reusable pack while automating the repeated work.
