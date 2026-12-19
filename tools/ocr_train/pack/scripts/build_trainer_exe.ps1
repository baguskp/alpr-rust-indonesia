param(
  [string]$Output = "$PSScriptRoot\..\trainer.exe"
)

$ErrorActionPreference = 'Stop'
$Launcher = Join-Path $PSScriptRoot '..\launcher'
if (-not (Get-Command go -ErrorAction SilentlyContinue)) {
  throw 'Go tidak ditemukan. Install Go 1.23+ lalu jalankan ulang.'
}

go build -C $Launcher -trimpath -ldflags='-s -w' -o $Output .
Write-Host "trainer.exe dibuat: $Output"
