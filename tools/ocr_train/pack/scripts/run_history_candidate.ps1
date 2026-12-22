param(
  [Parameter(Mandatory = $true)][string]$DatasetZip,
  [string]$WorkDir = "D:\alpr_ocr_work",
  [string]$VenvDir = "D:\alpr_ocr_venv",
  [string]$OutputDir = ""
)
$ErrorActionPreference = "Stop"
$PackDir = Split-Path -Parent $PSScriptRoot
$Runner = Join-Path $PackDir "run_history_candidate.py"
if (-not (Test-Path $Runner -PathType Leaf)) {
  $Runner = Join-Path (Split-Path -Parent $PackDir) "run_history_candidate.py"
}
if (-not (Test-Path $DatasetZip -PathType Leaf)) { throw "History ZIP not found: $DatasetZip" }
if (-not (Test-Path $Runner -PathType Leaf)) { throw "run_history_candidate.py not found beside trainer pack" }
if (-not $OutputDir) { $OutputDir = Join-Path $WorkDir "candidates" }

$py = Join-Path $VenvDir "Scripts\python.exe"
$setup = Join-Path $PSScriptRoot "setup.ps1"
$trainScript = Join-Path $WorkDir "PaddleOCR\tools\train.py"
$checkpoint = Join-Path $WorkDir "en_PP-OCRv4_rec_train\best_accuracy.pdparams"

function Test-TrainerReady {
  if (-not (Test-Path $py -PathType Leaf) -or
      -not (Test-Path $trainScript -PathType Leaf) -or
      -not (Test-Path $checkpoint -PathType Leaf)) {
    return $false
  }
  & $py -c "import paddle, onnxruntime, cv2" 2>$null
  return ($LASTEXITCODE -eq 0)
}

if (-not (Test-TrainerReady)) {
  if (-not (Test-Path $setup -PathType Leaf)) { throw "Trainer setup script not found: $setup" }
  & $setup -WorkDir $WorkDir -VenvDir $VenvDir -Device cuda
  if ($LASTEXITCODE -ne 0) { throw "Trainer setup failed" }
}
if (-not (Test-TrainerReady)) { throw "Trainer prerequisites are still missing after setup" }

$runnerArgs = @(
  $Runner,
  "--dataset-zip", $DatasetZip,
  "--work-dir", $WorkDir,
  "--output-dir", $OutputDir
)
& $py @runnerArgs
if ($LASTEXITCODE -ne 0) { throw "History candidate runner failed with exit code $LASTEXITCODE" }
