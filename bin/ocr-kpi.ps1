<#
.SYNOPSIS
    OCR performance regression gate.

.DESCRIPTION
    Runs the PP-OCRv6 engine over the checked-in benchmark frames and compares
    latency, peak RSS, and CER against crates/gr-ocr-engine/kpi/baseline.json.
    Exits non-zero on a regression.

    Deliberately NOT part of bin/rust-quality-gate.ps1: that gate only lints, and
    this needs a release build plus real inference. Run it before and after any
    change to gr-ocr-engine, gr-ocr-mnn, or the model set.

    CER is enforced everywhere because it is deterministic. Latency and RSS are
    only enforced when the CPU fingerprint matches the one in the baseline —
    otherwise they are reported and skipped, since they are properties of the
    machine as much as of the code.

.PARAMETER Record
    Overwrite the baseline with this run instead of checking against it. Use
    after a deliberate, understood performance change, and commit the result.

.PARAMETER Threads
    MNN worker threads. Defaults to 4, matching production's CPU budget while
    a game is running. See crates/gr-ocr-engine/AGENTS.md before changing it.

.PARAMETER Datasets
    Comma-separated corpus directories. Defaults to every checked-in game, and
    the baseline records which ones it was measured on: CER across different
    corpora is not comparable, so a mismatch fails the gate rather than being
    silently compared. Add a game here when you add it under tweaks/, then
    re-record.

    One game is not enough to tune against. The shipped limit_side_len of 640
    and the 640 recognition width cap were both measured on tweaks/gta3de alone,
    read CER 0.000 there, and cost CER 0.163 on the two games added later.

.EXAMPLE
    bun run kpi:ocr
    bun run kpi:ocr:record
#>
[CmdletBinding()]
param(
    [switch]$Record,
    [int]$Threads = 4,
    [int]$Iterations = 40,
    [int]$Warmup = 10,
    [string]$Datasets = 'tweaks/gta3de,tweaks/broken-sword-shadow-of-the-templars-reforged,tweaks/call-of-duty-2,tweaks/mafia-2'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$RepoRoot = Split-Path -Parent $PSScriptRoot
$models = Join-Path $RepoRoot 'resources/ocr-models/det.mnn'
if (-not (Test-Path $models)) {
    throw "No model set at $models - run bin/convert-ocr-models.ps1 first"
}

# Recording deserves a longer run: a baseline built from a noisy sample either
# bakes in slack or causes false failures for everyone afterwards.
if ($Record) {
    $Iterations = [Math]::Max($Iterations, 80)
    $Warmup = [Math]::Max($Warmup, 20)
}

$mode = if ($Record) { '--record' } else { '--check' }

Push-Location $RepoRoot
try {
    cargo run --release -p gr-ocr-engine --features mnn --example engine_bench -- `
        --threads $Threads --precision low --iter $Iterations --warmup $Warmup `
        --datasets $Datasets $mode
    exit $LASTEXITCODE
}
finally {
    Pop-Location
}
