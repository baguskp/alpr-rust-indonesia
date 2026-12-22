# History OCR Candidate Trainer Pack Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make History-to-OCR candidate training repeatable from a private History ZIP and emit a validated, non-active candidate bundle from the reusable trainer pack.

**Architecture:** A Python dataset builder safely reads `plate-dataset.zip`, removes duplicate/conflicting crops, creates deterministic plate-label-grouped train/validation/test data, and adds synthetic train/validation samples. A PowerShell entry point calls a Python orchestrator that trains through existing PaddleOCR tools, exports ONNX, validates and benchmarks it, then creates a candidate ZIP; the pack builder includes these tools but no dataset by default.

**Tech Stack:** Python 3.12, Pillow, NumPy, OpenCV headless, ONNX Runtime, PaddleOCR 2.7, PowerShell, Python `unittest`, ZIP/CSV standard libraries.

**Spec:** `docs/superpowers/specs/2026-12-22-history-ocr-candidate-trainer-pack-design.md`

## Global Constraints

- Accept a manually exported History ZIP; do not call the production VISTA API or store JWT/trainer tokens.
- Treat the input ZIP as untrusted; reject unsafe members, more than 5,000 images, an image above 16 MiB or 20 million decoded pixels, or over 512 MiB total uncompressed content.
- Keep normalized plate labels in only one split; target 74% train, 12% validation, and 14% test with recorded seed `20261222` by default.
- Add 1,000 synthetic train and 200 synthetic validation samples by default; never add synthetic samples to test.
- A failed training/export/model-contract/test-set check must not create a candidate bundle.
- The bundle contains ONNX, dictionary, hashes, configuration, aggregate metrics, and caveats only; it contains no History crops or raw plate labels.
- Do not change active OCR settings, production DB/snapshots, gates, webhooks, deploy, or activate a model.
- Regenerate tracked `backend/assets/trainer_pack.zip` without a dataset; including one requires explicit `--dataset-zip`.
- Preserve unrelated worktree changes; stage only files named in each task. Set Git author and committer variables per `AGENTS.md` for each commit.
- Use TDD for new logic: write a failing test, run it, implement the smallest fix, rerun the targeted test, then commit.

---

### Task 1: Add deterministic three-way label-grouped splitting (completed)

**Files:**
- Modify: `tools/ocr_train/split_dataset.py`
- Create: `tools/ocr_train/test_split_dataset.py`

**Interfaces:**
- Produces `split_real_rows_three_way(rows: list[tuple[object, str]], rng: random.Random, val_frac: float = 0.12, test_frac: float = 0.14) -> tuple[list[tuple[object, str]], list[tuple[object, str]], list[tuple[object, str]]]` where each split contains the original `(payload, normalized_label)` tuples.
- Every label group remains intact; all rows appear exactly once; all three splits contain at least one label when there are at least three distinct labels.

- [x] **Step 1: Write failing split tests**

```python
import random
import unittest

from split_dataset import split_real_rows_three_way

class ThreeWaySplitTests(unittest.TestCase):
    def test_is_deterministic_and_keeps_each_label_in_one_split(self):
        rows = [(i, label) for i, label in enumerate(
            ["B1234CD"] * 3 + ["D5678EF"] * 2 + ["L9012GH"] * 4 + ["W7777AA"]
        )]
        first = split_real_rows_three_way(rows, random.Random(7), 0.12, 0.14)
        second = split_real_rows_three_way(rows, random.Random(7), 0.12, 0.14)
        self.assertEqual(first, second)
        owners = [{label for _, label in split} for split in first]
        self.assertFalse(owners[0] & owners[1] or owners[0] & owners[2] or owners[1] & owners[2])
        self.assertEqual(sum(map(len, first)), len(rows))
        self.assertTrue(all(owners))

    def test_rejects_invalid_fractions_and_too_few_label_groups(self):
        with self.assertRaises(ValueError):
            split_real_rows_three_way([], random.Random(1), 0.5, 0.5)
        with self.assertRaises(ValueError):
            split_real_rows_three_way([(1, "B1234CD"), (2, "B1234CD")], random.Random(1), 0.12, 0.14)
```

- [x] **Step 2: Run the targeted tests and verify the expected missing-function failure**

Run: `python -m unittest discover -s tools/ocr_train -p "test_split_dataset.py" -v`
Expected: FAIL because `split_real_rows_three_way` does not exist.

- [x] **Step 3: Implement the three-way split**

Group by label, shuffle labels with the supplied RNG, and assign whole groups toward sample-count targets while reserving at least one label for validation and test. Reject non-positive validation/test fractions, fractions whose sum is at least one, and fewer than three unique labels. Return rows in the shuffled group order.

```python
def split_real_rows_three_way(rows, rng, val_frac=0.12, test_frac=0.14):
    if val_frac <= 0 or test_frac <= 0 or val_frac + test_frac >= 1:
        raise ValueError("validation and test fractions must be positive and sum below one")
    groups = defaultdict(list)
    for row in rows:
        groups[row[1]].append(row)
    labels = list(groups)
    if len(labels) < 3:
        raise ValueError("three-way split requires at least three distinct labels")
    rng.shuffle(labels)
    train_target = max(1, round(len(rows) * (1 - val_frac - test_frac)))
    val_target = max(1, round(len(rows) * val_frac))
    train_labels, val_labels, test_labels = [], [], []
    train_count = val_count = 0
    for index, label in enumerate(labels):
        remaining = len(labels) - index
        if train_count < train_target and remaining > 2:
            train_labels.append(label)
            train_count += len(groups[label])
        elif val_count < val_target and remaining > 1:
            val_labels.append(label)
            val_count += len(groups[label])
        else:
            test_labels.append(label)
    collect = lambda selected: [row for label in selected for row in groups[label]]
    return collect(train_labels), collect(val_labels), collect(test_labels)
```

Use small private helpers only if they keep `split_real_rows` and the new function readable; do not change the existing two-way helper's behavior.

- [x] **Step 4: Rerun the targeted tests**

Run: `python -m unittest discover -s tools/ocr_train -p "test_split_dataset.py" -v`
Expected: all three-way tests pass, including determinism and no label leakage.

- [x] **Step 5: Commit the tested splitter**

```bash
git add tools/ocr_train/split_dataset.py tools/ocr_train/test_split_dataset.py
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(ocr): split candidate data three ways"
```

---

### Task 2: Build a safe History-ZIP dataset preparer (completed)

**Files:**
- Create: `tools/ocr_train/prepare_history_candidate.py`
- Create: `tools/ocr_train/test_prepare_history_candidate.py`
- Consume: `tools/ocr_train/split_dataset.py`, `tools/synth_ocr_dataset.py`, `tools/ocr_train/benchmark_utils.py`

**Interfaces:**
- CLI: `python prepare_history_candidate.py --input ZIP --out DATASET_DIR [--seed 20261222] [--synth-train 1000] [--synth-val 200]`.
- Python: `prepare_dataset(source_zip: Path, out_dir: Path, seed: int = 20261222, synth_train: int = 1000, synth_val: int = 200) -> dict`.
- Helpers: `safe_member(info: zipfile.ZipInfo) -> bool` and `safe_image_member(file_field: str) -> str`; both reject unsafe ZIP paths before any bytes are written.
- Outputs: `images/`, `rec_gt_train.txt`, `rec_gt_val.txt`, `rec_gt_test.txt`, `test.csv` with `image,label` columns, `charset_nospace.txt`, and `dataset_manifest.json`. Refuse a non-empty output directory. Manifest contains counts and hashes only, never plate values.

- [x] **Step 1: Write fixture-based failing tests**

Create a temporary `plate-dataset.zip` in each test with `dataset.csv` columns `file,label,plate_ocr,plate_raw,ocr_model,verification` plus small valid PNGs. Cover: accepted verified/corrected rows; `?`/invalid labels and unsupported verification rejected; same-byte/same-label duplicates retained once; same-byte/conflicting-label copies both removed; deterministic splits; no label crossing splits; traversal/backslash paths, symlinks, duplicate archive members, non-empty output, image-count/size/decoded-pixel bounds rejected; corrupt image skipped and counted. Keep size limits as module constants and patch them to small values in boundary tests. Set synthetic counts to zero in these tests so no font/GPU is needed.

```python
with tempfile.TemporaryDirectory() as tmp:
    archive = make_history_zip(Path(tmp), rows, images)
    manifest = prepare_dataset(archive, Path(tmp) / "prepared", seed=7, synth_train=0, synth_val=0)
    self.assertGreater(manifest["splits"]["test"]["samples"], 0)
    self.assertTrue((Path(tmp) / "prepared" / "test.csv").is_file())
```

- [x] **Step 2: Run the new tests and verify the expected missing-module failure**

Run: `python -m unittest discover -s tools/ocr_train -p "test_prepare_history_candidate.py" -v`
Expected: FAIL because the preparer module and `prepare_dataset` do not exist.

- [x] **Step 3: Implement archive validation and real-row preparation**

Read ZIP entries without `extractall`; reject absolute/traversal/backslash names, symlinks, duplicate member names, unknown members, more than 5,000 image entries, a single image over 16 MiB or 20 million decoded pixels, or total uncompressed size over 512 MiB. Require `dataset.csv` and the documented headers. Resolve each CSV `file` only to a safe `images/<basename>` member. Refuse a non-empty output directory. Decode with Pillow and save sanitized RGB JPEGs at quality 90, matching `build_colab_dataset.py`. Normalize labels using the Indonesian layout (`1–2` letters, `1–4` digits not beginning with zero, `1–3` letters); accept only `verified`/`corrected` rows and reject labels containing `?`.

Deduplicate on image-byte SHA-256: keep one row for identical bytes with the same label; drop all rows for a byte hash associated with multiple labels. Copy accepted files under generated safe names, then use `split_real_rows_three_way` with a fixed `random.Random(seed)`. Training labels use the existing spaced format (for example `B 1234 CD`); test labels are normalized no-space strings for `benchmark_ocr_candidates.py`.

```python
with zipfile.ZipFile(source_zip) as archive:
    infos = archive.infolist()
    names = [info.filename for info in infos]
    if len(names) != len(set(names)) or any(not safe_member(info) for info in infos):
        raise ValueError("unsafe or duplicate ZIP member")
    if sum(info.file_size for info in infos) > MAX_UNCOMPRESSED_BYTES:
        raise ValueError("ZIP exceeds uncompressed size limit")
    csv_bytes = archive.read("dataset.csv")
    image_bytes = archive.read(safe_image_member(csv_row["file"]))
```

- [x] **Step 4: Add synthetic rows, dictionary, and count-only manifest**

For nonzero defaults, call the existing `synth_ocr_dataset.py` with the pack's fonts and the same seed, then append its train/validation rows. Keep test real-only. Write 36 one-character dictionary lines in `A-Z0-9` order and a CSV header exactly `image,label`. Record input/archive hash, seed, ratios, input/accepted/rejected/duplicate/conflict counts, per-split samples and unique-label counts, and synthetic counts; omit labels, crop contents, and credentials.

- [x] **Step 5: Rerun the preparer tests and commit**

Run: `python -m unittest discover -s tools/ocr_train -p "test_prepare_history_candidate.py" -v`
Expected: all archive-safety, filtering, deduplication, split, and output-file assertions pass.

```bash
git add tools/ocr_train/prepare_history_candidate.py tools/ocr_train/test_prepare_history_candidate.py
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(ocr): prepare verified History candidate data"
```

---

### Task 3: Add strict candidate validation and non-data bundle creation (completed)

**Files:**
- Create: `tools/ocr_train/finalize_history_candidate.py`
- Create: `tools/ocr_train/test_finalize_history_candidate.py`
- Modify: `tools/ocr_train/benchmark_utils.py`, `tools/ocr_train/test_benchmark_utils.py`
- Reuse: `tools/ocr_train/benchmark_ocr_candidates.py`

**Interfaces:**
- CLI: `python finalize_history_candidate.py --model MODEL.onnx --dict charset_nospace.txt --test-csv test.csv --manifest dataset_manifest.json --out candidate.zip --run-id RUN_ID`.
- Python: `validate_dictionary(path: Path) -> list[str]`, `validate_model(model_path: Path, dictionary: list[str]) -> None`, and `create_candidate_bundle(model_path: Path, dictionary_path: Path, metrics: dict[str, object], dataset_manifest: dict[str, object], output_path: Path, run_id: str) -> Path`.

- [x] **Step 1: Write failing tests**

Test exact dictionary ordering/content, rejection of duplicate/missing dictionary characters, rejection of wrong ONNX input/output contracts using a mocked `onnxruntime.InferenceSession`, and successful candidate ZIP contents using a mocked benchmark result. Add a `benchmark_utils.score` assertion for p50 latency as well as p95. Assert the ZIP contains only the model, dictionary, `manifest.json`, `metrics.json`, and README—never `images/`, `test.csv`, or labels.

```python
with zipfile.ZipFile(bundle) as zf:
    self.assertEqual(set(zf.namelist()), {
        "candidate.onnx", "charset_nospace.txt", "manifest.json", "metrics.json", "README.txt"
    })
```

- [x] **Step 2: Run the new tests and verify the expected missing-module failure**

Run: `python -m unittest discover -s tools/ocr_train -p "test_finalize_history_candidate.py" -v`
Expected: FAIL because the finalizer functions do not exist.

- [x] **Step 3: Implement strict model/dictionary and test-set checks**

Require dictionary lines exactly `A-Z0-9`, unique and nonempty. Load ONNX with CPUExecutionProvider; require input shape ending `[3,48,320]`, CTC output with 38 classes, and successful inference on a real test crop. Add `p50_latency_ms` to `benchmark_utils.score` using its existing `percentile` helper while retaining current metric keys. Use `benchmark_ocr_candidates.benchmark_onnx` for OCR-only test scoring and abort if the scored sample count differs from the test CSV/manifest count.

```python
import onnxruntime
from benchmark_ocr_candidates import benchmark_onnx, load_rows

chars = dictionary_path.read_text(encoding="utf-8").splitlines()
if chars != list("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"):
    raise ValueError("dictionary must be the unique 36-character A-Z0-9 sequence")
session = onnxruntime.InferenceSession(str(model_path), providers=["CPUExecutionProvider"])
if list(session.get_inputs()[0].shape[-3:]) != [3, 48, 320]:
    raise ValueError("candidate ONNX input contract mismatch")
expected_test_rows = int(dataset_manifest["splits"]["test"]["samples"])
metrics = benchmark_onnx(str(model_path), load_rows(str(test_csv)))
if int(metrics["samples"]) != expected_test_rows:
    raise ValueError("not every held-out test crop was scored")
```

- [x] **Step 4: Implement safe candidate ZIP creation**

Hash ONNX and dictionary with SHA-256. Include only their bytes, sanitized training/run metadata from the dataset manifest, aggregate benchmark metrics, and a README declaring that this is a non-active crop-level OCR candidate. Write to a temporary file in the output directory and atomically rename only after all checks succeed; never include test data or raw labels.

- [x] **Step 5: Rerun finalizer tests and commit**

Run: `python -m unittest discover -s tools/ocr_train -p "test_finalize_history_candidate.py" -v`
Expected: strict contract failures abort; valid mocked runs produce the exact safe ZIP member set.

```bash
git add tools/ocr_train/finalize_history_candidate.py tools/ocr_train/test_finalize_history_candidate.py tools/ocr_train/benchmark_utils.py tools/ocr_train/test_benchmark_utils.py
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(ocr): validate and bundle candidate models"
```

---

### Task 4: Support per-run config paths without breaking trainer setup (completed)

**Files:**
- Modify: `tools/ocr_train/pack/scripts/make_config.py`
- Create: `tools/ocr_train/test_make_config.py`

**Interfaces:**
- Preserve the existing three positional arguments `workdir template out` used by `setup.ps1`.
- Add optional `--dataset-dir PATH` and `--save-model-dir PATH`; defaults remain the current `workdir/dataset_ocr` and `workdir/out_ocr`.

- [x] **Step 1: Write a temporary-YAML config test**

Create a small PaddleOCR-shaped YAML in a temporary directory, invoke `make_config.py` with explicit dataset/output paths, and assert `Global.save_model_dir`, `Global.character_dict_path`, and Train/Eval `data_dir`/label paths point at that run directory. Add a second assertion that the legacy three-argument invocation retains its old paths.

```python
result = subprocess.run(
    [sys.executable, str(script), str(work_dir), str(template), str(output),
     "--dataset-dir", str(dataset_dir), "--save-model-dir", str(model_dir)],
    check=True, capture_output=True, text=True,
)
config = yaml.safe_load(output.read_text(encoding="utf-8"))
self.assertEqual(config["Global"]["save_model_dir"], model_dir.as_posix())
self.assertEqual(config["Train"]["dataset"]["data_dir"], dataset_dir.as_posix())
```

- [x] **Step 2: Run the test and verify the expected missing-argument behavior**

Run: `python -m unittest discover -s tools/ocr_train -p "test_make_config.py" -v`
Expected: FAIL because the script does not accept path overrides.

- [x] **Step 3: Add optional path arguments**

Parse arguments with `argparse`, retain positional compatibility, and use the resolved dataset/output paths only for the corresponding config fields. Keep 20 epochs, batch sizes, pretrained checkpoint, dictionary filename, and all other values unchanged.

```python
ap.add_argument("workdir")
ap.add_argument("template")
ap.add_argument("out")
ap.add_argument("--dataset-dir")
ap.add_argument("--save-model-dir")
args = ap.parse_args()
dataset_dir = Path(args.dataset_dir or Path(args.workdir) / "dataset_ocr").resolve()
save_model_dir = Path(args.save_model_dir or Path(args.workdir) / "out_ocr").resolve()
```

- [x] **Step 4: Rerun both config tests and commit**

Run: `python -m unittest discover -s tools/ocr_train -p "test_make_config.py" -v`
Expected: both new and legacy path assertions pass.

```bash
git add tools/ocr_train/pack/scripts/make_config.py tools/ocr_train/test_make_config.py
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "refactor(ocr): allow isolated candidate run paths"
```

---

### Task 5: Add the one-command host runner (completed)

**Files:**
- Create: `tools/ocr_train/run_history_candidate.py`
- Create: `tools/ocr_train/pack/scripts/run_history_candidate.ps1`
- Create: `tools/ocr_train/test_run_history_candidate.py`
- Modify: `tools/ocr_train/pack/scripts/setup.ps1`

**Interfaces:**
- Python API: `run_candidate(dataset_zip: Path, work_dir: Path, output_dir: Path, seed: int = 20261222) -> Path`; CLI accepts `--dataset-zip`, `--work-dir`, and `--output-dir`, uses the active venv Python (`sys.executable`), creates a unique run directory under `work-dir/runs/`, and returns the candidate ZIP path.
- PowerShell CLI accepts `-DatasetZip`, `-WorkDir`, `-VenvDir`, and `-OutputDir`, invokes existing setup only when Python/PaddleOCR/pretrained files are missing, then calls the Python runner.

- [x] **Step 1: Write orchestrator tests with mocked subprocesses**

Test successful stage order (prepare → config → PaddleOCR `tools/train.py` → `export_onnx.py` → finalizer) and assert a nonzero train/export command prevents all later stages. Test path resolution in both repository source layout and extracted `trainer_pack/` layout. Keep tests CPU-only and do not create a trainer server or call HTTP.

```python
from subprocess import CalledProcessError, CompletedProcess
from unittest.mock import patch

dataset_zip = Path("plate-dataset.zip")
work_dir = Path("trainer-work")
output_dir = Path("candidate-output")
with patch("run_history_candidate.subprocess.run") as run:
    run.side_effect = [CompletedProcess([], 0), CompletedProcess([], 0), CalledProcessError(1, ["train.py"])]
    with self.assertRaises(CalledProcessError):
        run_candidate(dataset_zip, work_dir, output_dir)
    self.assertEqual(run.call_count, 3)  # prepare + config + failed train; no export/finalize
```

- [x] **Step 2: Run the new orchestrator tests and verify the expected missing-module failure**

Run: `python -m unittest discover -s tools/ocr_train -p "test_run_history_candidate.py" -v`
Expected: FAIL because the runner module does not exist.

- [x] **Step 3: Implement Python orchestration and PowerShell entry point**

The runner creates a fresh UTC run directory so prior `out_ocr` files are never overwritten, invokes the preparer with default seed/synthetic counts, calls `make_config.py` with the run-specific data/output paths, trains with the existing PaddleOCR `tools/train.py`, exports through `export_onnx.py`, places the matching dictionary beside ONNX for the existing benchmark helper, and invokes the finalizer. Use checked subprocess calls and stop on the first failure. The PowerShell script validates the input file, calls `setup.ps1` only if its venv/repository/checkpoint prerequisites or required imports (`paddle`, `onnxruntime`, `cv2`) are missing, then starts the runner with explicit paths. Do not pass `plate-dataset.zip` to `setup.ps1`; that setup argument expects the already-prepared PaddleOCR `dataset_ocr.zip`. Resolve the Python runner from the pack root when extracted, or from the sibling `tools/ocr_train` directory when invoked from the repository source layout.

```python
def run_checked(command: list[str], cwd: Path) -> None:
    subprocess.run(command, check=True, cwd=cwd)

for command, cwd in stages:
    run_checked(command, cwd)
```

Add `opencv-python-headless` to the existing setup pip install because `benchmark_ocr_candidates.py` imports `cv2`. Do not change the PaddlePaddle/CUDA versions or install a Docker GPU runtime.

- [x] **Step 4: Test runner failure propagation and PowerShell parseability**

Run: `python -m unittest discover -s tools/ocr_train -p "test_run_history_candidate.py" -v`
Expected: stage order and stop-on-failure tests pass.

Run PowerShell parser without training:

```powershell
$tokens=$null; $errors=$null
[System.Management.Automation.Language.Parser]::ParseFile(
  (Resolve-Path 'tools/ocr_train/pack/scripts/run_history_candidate.ps1'),
  [ref]$tokens, [ref]$errors
) | Out-Null
if ($errors.Count) { $errors | Format-List; exit 1 }
```

Expected: no parser errors.

- [x] **Step 5: Commit runner and config orchestration**

```bash
git add tools/ocr_train/run_history_candidate.py tools/ocr_train/pack/scripts/run_history_candidate.ps1 tools/ocr_train/test_run_history_candidate.py tools/ocr_train/pack/scripts/setup.ps1
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "feat(ocr): automate History candidate training runs"
```

---

### Task 6: Package the workflow safely in the trainer ZIP (completed)

**Files:**
- Modify: `tools/ocr_train/build_trainer_pack.py`
- Create: `tools/ocr_train/test_build_trainer_pack.py`
- Regenerate: `backend/assets/trainer_pack.zip`

**Interfaces:**
- `--dataset-zip` defaults to `None`; a supplied path must exist and is the only way to include `dataset_ocr.zip`.
- The ZIP includes `prepare_history_candidate.py`, `run_history_candidate.py`, `finalize_history_candidate.py`, `benchmark_ocr_candidates.py`, `benchmark_utils.py`, `split_dataset.py`, existing trainer/export/synthesis tools, and all `pack/scripts/*` including the new PowerShell entry point.

- [x] **Step 1: Write failing package-content tests**

Build to a temporary output and assert the default ZIP includes all runtime imports and runner scripts but not `trainer_pack/dataset_ocr.zip`. Build a second ZIP with an explicit tiny dataset and assert that entry exists. Assert a nonexistent explicit dataset path fails.

- [x] **Step 2: Run the builder tests and verify the expected default-dataset failure**

Run: `python -m unittest discover -s tools/ocr_train -p "test_build_trainer_pack.py" -v`
Expected: FAIL because the builder currently defaults to `D:/Downloads/dataset_ocr.zip` and omits runtime helpers.

- [x] **Step 3: Update the builder**

Make dataset inclusion opt-in, fail clearly on an explicit missing dataset, and add all listed runtime helpers. Keep launcher/font/config packaging. No History export is copied into the base ZIP.

```python
ap.add_argument("--dataset-zip", type=Path, default=None)
if args.dataset_zip is not None:
    if not args.dataset_zip.is_file():
        ap.error(f"dataset ZIP tidak ditemukan: {args.dataset_zip}")
    add_file(z, args.dataset_zip, "dataset_ocr.zip")
```

- [x] **Step 4: Rebuild and inspect the tracked trainer ZIP**

Run: `python -m unittest discover -s tools/ocr_train -p "test_build_trainer_pack.py" -v`
Expected: default/opt-in dataset cases pass.

Run: `python tools/ocr_train/build_trainer_pack.py --out backend/assets/trainer_pack.zip`
Expected: build succeeds with no `dataset_ocr.zip` entry. Verify with:

```python
with zipfile.ZipFile("backend/assets/trainer_pack.zip") as zf:
    assert zf.testzip() is None
    names = set(zf.namelist())
    assert "trainer_pack/prepare_history_candidate.py" in names
    assert "trainer_pack/finalize_history_candidate.py" in names
    assert "trainer_pack/scripts/run_history_candidate.ps1" in names
    assert "trainer_pack/split_dataset.py" in names
    assert "trainer_pack/dataset_ocr.zip" not in names
```

- [x] **Step 5: Commit pack builder and safe default ZIP**

```bash
git add tools/ocr_train/build_trainer_pack.py tools/ocr_train/test_build_trainer_pack.py backend/assets/trainer_pack.zip
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "build(ocr): package safe candidate workflow"
```

---

### Task 7: Document usage and record the field observation (completed)

**Files:**
- Modify: `tools/ocr_train/pack/README.md`
- Modify: `docs/TRAIN_OCR.md`
- Modify: `docs/VISTA_OCR_CANDIDATE_2026-12-22.md`
- Regenerate: `backend/assets/trainer_pack.zip` (embed the updated pack README)

- [x] **Step 1: Document the runtime input and exact command**

Add the History → Export ZIP steps and the `run_history_candidate.ps1` command with the four parameters. State that setup may download dependencies/checkpoint once, History ZIP is private runtime input, and the candidate bundle is separate from the trainer pack.

- [x] **Step 2: Document output and limitations**

Explain bundle contents, deterministic split/seed, synthetic counts, OCR-only holdout, lack of passage IDs in History ZIP, and that Rust full-frame evaluation plus explicit operator approval remain necessary before activation. State that the runner never activates or deploys a model.

- [x] **Step 3: Correct the candidate report's current-status wording**

Preserve the earlier benchmark/staging facts as historical. Add the read-only morning status: user-reported positive observation; DB setting pointed at the candidate; 21 reads from 00:02:32–00:17:42 WIB with 6 `VERIFIED`, 7 `CORRECTED`, 6 `UNVERIFIABLE`, and 2 without status. Do not include plate strings. Make clear the sample is not an accuracy benchmark and this implementation did not activate/deactivate the candidate.

- [x] **Step 4: Check docs for stale statements and secrets**

Run `git diff --check`. Search the edited docs for stale assertions that the active model is PP-OCRv6 Small/non-active, and for token/JWT values. Keep historical wording only when clearly dated/contextualized.

- [x] **Step 5: Commit documentation**

```bash
git add tools/ocr_train/pack/README.md docs/TRAIN_OCR.md docs/VISTA_OCR_CANDIDATE_2026-12-22.md backend/assets/trainer_pack.zip
GIT_AUTHOR_NAME=baguskp GIT_AUTHOR_EMAIL=baguskp@users.noreply.github.com GIT_COMMITTER_NAME=baguskp GIT_COMMITTER_EMAIL=baguskp@users.noreply.github.com git commit -m "docs(ocr): document candidate training workflow"
```

---

### Task 8: Run final verification (completed)

**Files:** No further source edits unless verification finds a defect.

- [x] **Step 1: Run all OCR tool unit tests**

Run: `python -m unittest discover -s tools/ocr_train -p "test_*.py" -v`
Expected: all existing and new OCR tool tests pass.

- [x] **Step 2: Compile new Python entry points**

Run: `python -m py_compile tools/ocr_train/prepare_history_candidate.py tools/ocr_train/finalize_history_candidate.py tools/ocr_train/run_history_candidate.py tools/ocr_train/build_trainer_pack.py tools/ocr_train/pack/scripts/make_config.py`
Expected: exit code 0.

- [x] **Step 3: Run Rust regression tests using the repo's documented container command**

Use the `AGENTS.md` Rust test recipe with `SQLX_OFFLINE=true cargo test --locked`. Expected: all tests pass; no Rust source or migrations are changed by this feature.

- [x] **Step 4: Verify final diff and isolation**

Run `git diff --check`, inspect `git status --short`, and inspect `git diff --stat d34e050..HEAD`. Confirm no production API/DB, frontend, model activation, or deploy files changed and unrelated pre-existing worktree changes remain unstaged.

- [x] **Step 5: Report verification and the unrun GPU gate**

Report unit/build results and the regenerated pack contents. Do not run full GPU training or touch production volumes in this implementation; a real GPU end-to-end run requires an explicit operator run using a private History ZIP.
