<#
.SYNOPSIS
    Regenerates resources/ocr-models/ from PaddleOCR's published PP-OCRv6 ONNX weights.

.DESCRIPTION
    Developer-only tooling. The converted .mnn files and the charset are committed,
    so this is never needed to build or run the app — only to change model tier,
    quantisation, or PP-OCR version.

    Steps:
      1. Build MNNConvert from modules/MNN. The cached converter is keyed by the
         submodule's git revision, so moving modules/MNN rebuilds it. Cache
         population is serialized by a named mutex; the lock is held through
         conversions so a forced rebuild cannot overlap one.
      2. Download inference.onnx + inference.yml for the detection and recognition
         models from Hugging Face into a cache keyed by the model repository (a
         warm small cache cannot be reused for another tier). Downloads land in a
         temporary file and become visible only when complete.
      3. Extract PostProcess.character_dict, validate the ONNX files, and verify
         the charset covers the languages this script supports.
      4. Slice the recogniser's final classifier to bin/ocr-latin-keep.txt (the
         canonical Polish/English set, separate from generated output). -FullCharset
         converts the full multilingual recogniser instead.
      5. Convert into an isolated staging directory and smoke-test it on known
         Polish and English samples with a tight CER bound, using a Cargo-built
         engine_bench so a stale binary cannot validate a different runtime.
         Publish det.mnn + rec.mnn + keys.txt together, touching only
         converter-owned files; an unmanaged destination is rejected before
         anything moves, and an interrupted swap is recovered on retry.

    The shipped set is det.mnn + rec.mnn + keys.txt. AlsoConvert adds suffixed
    comparison files to the published directory; the app always opens the plain
    names. All tuning lives in Rust — see crates/gr-ocr-engine/src/manifest.rs.

    The default set covers Polish and English subtitles: printable ASCII,
    Polish letters, and common punctuation and symbols supported by the
    original dictionary. -FullCharset converts the full 18,708-entry
    dictionary for developer use.

    Slicing and ONNX validation need Python with `onnx` and `numpy` installed.
    Deliberately NOT using `pip install MNN`: the converter is always built from
    modules/MNN so it cannot drift from the runtime.

.PARAMETER Tier
    PP-OCRv6 tier: tiny, small, or medium. Default: small.

.PARAMETER Precision
    Precision of the shipped det.mnn / rec.mnn: fp32, fp16, or int8.
    Default fp16.

.PARAMETER AlsoConvert
    Extra precisions to emit alongside, suffixed (det.fp32.mnn). For comparison
    runs only — the app loads the plain det.mnn / rec.mnn.

.PARAMETER OutDir
    Destination. Default: resources/ocr-models. Relative paths resolve against
    the PowerShell location. The directory may be absent or contain only files
    this converter owns (det.mnn, rec.mnn, keys.txt, and suffixed precision
    variants); anything else is rejected before a file is moved.

.PARAMETER FullCharset
    Convert the full multilingual recogniser for developer use. Writes the
    full 18,708-entry keys.txt.

.PARAMETER KeepSet
    Polish/English keep list used when -FullCharset is not set. Defaults to
    bin/ocr-latin-keep.txt, so regeneration never depends on previous output.
#>
[CmdletBinding()]
param(
    [ValidateSet('tiny', 'small', 'medium')]
    [string]$Tier = 'small',

    # Precision of the shipped weights. Whichever is chosen is written as the
    # plain `det.mnn` / `rec.mnn` the engine loads by name — the model set is
    # always exactly det.mnn + rec.mnn + keys.txt. Tuning is not shipped
    # alongside the weights; it lives in crates/gr-ocr-engine/src/manifest.rs.
    #
    # fp16 by default: measured on tweaks/gta3de it matches fp32's 25.1 ms and
    # CER 0.000 at 83 MB peak RSS instead of 97 MB.
    #
    # int8 is available but NOT recommended. An 8-bit weight-quantised
    # *detector* produced garbage under MNN 3.6.1 (CER 1.000, symmetric and
    # asymmetric alike) and only looked fast because it detected almost
    # nothing. Re-check that on 3.6.2 before relying on int8. The int8
    # *recognizer* was fine (CER 0.000) and saved ~20 MB, but cost ~8 ms.
    [ValidateSet('fp32', 'fp16', 'int8')]
    [string]$Precision = 'fp16',

    # Extra precisions to emit alongside the shipped one, suffixed
    # (`det.fp32.mnn`, `rec.int8.mnn`). For comparison runs; not loaded by the
    # app, which only ever opens the plain `det.mnn` / `rec.mnn`.
    [ValidateSet('fp32', 'fp16', 'int8')]
    [string[]]$AlsoConvert = @(),

    [string]$OutDir,

    [switch]$FullCharset,

    [string]$KeepSet,

    [switch]$RebuildConverter
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$RepoRoot = Split-Path -Parent $PSScriptRoot
$MnnSrc = Join-Path $RepoRoot 'modules/MNN'
$ConverterDir = Join-Path $RepoRoot 'target/mnn-converter'
$CacheDir = Join-Path $RepoRoot 'target/ocr-model-cache'
$BuildRoot = Join-Path $RepoRoot 'target/ocr-model-build'
$ConverterStamp = Join-Path $ConverterDir '.mnn-revision'
if (-not $OutDir) { $OutDir = Join-Path $RepoRoot 'resources/ocr-models' }
if (-not $KeepSet) { $KeepSet = Join-Path $RepoRoot 'bin/ocr-latin-keep.txt' }
. (Join-Path $PSScriptRoot 'ocr-model-set.ps1')
$invocationBase = (Get-Location).ProviderPath
if (-not $invocationBase) { $invocationBase = (Get-Location).Path }
$OutDir = Resolve-OutputPath $OutDir $invocationBase
$KeepSet = Resolve-OutputPath $KeepSet $invocationBase

# Every invocation gets its own work and staging directory. MNNConvert writes
# scratch files into its current directory, so two concurrent invocations must
# never share one; this also means a failed run cannot touch the previous set.
$StageId = '{0}-{1}-{2}' -f (Get-Date -Format 'yyyyMMddHHmmss'), $PID, ([guid]::NewGuid().ToString('N').Substring(0, 8))
$StageDir = Join-Path $BuildRoot $StageId
$StageOut = Join-Path $StageDir 'out'

function Write-Step($message) { Write-Host "==> $message" -ForegroundColor Cyan }

function Get-MnnRevision {
    $result = Invoke-Native git @('-C', $MnnSrc, 'rev-parse', 'HEAD')
    if ($result.Code -eq 0 -and $result.Output.Trim()) {
        return ($result.Output -split "`n" | Select-Object -First 1).Trim()
    }
    return $null
}

# Pick a Visual Studio generator that is actually installed. The default
# generator can point at a stale Visual Studio instance; vswhere knows the
# registered BuildTools/Community installs.
function Get-VsGenerator {
    if ($env:OS -ne 'Windows_NT') { return $null }
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (-not (Test-Path $vswhere)) { return $null }
    $version = Invoke-Native $vswhere @(
        '-latest', '-products', '*',
        '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64',
        '-property', 'installationVersion'
    )
    if ($version.Code -ne 0 -or -not $version.Output.Trim()) { return $null }
    $major = (($version.Output -split "`n")[0].Trim() -split '\.')[0]
    switch ($major) {
        '16' { return 'Visual Studio 16 2019' }
        '17' { return 'Visual Studio 17 2022' }
        '18' { return 'Visual Studio 18 2026' }
        default { return $null }
    }
}

# --- 1. MNNConvert -----------------------------------------------------------

function Resolve-MnnConvert {
    $revision = Get-MnnRevision
    if (-not $revision) { return $null }
    $candidates = @(
        (Join-Path $ConverterDir 'Release/MNNConvert.exe'),
        (Join-Path $ConverterDir 'MNNConvert.exe'),
        (Join-Path $ConverterDir 'MNNConvert')
    )
    foreach ($candidate in $candidates) {
        if (-not (Test-Path $candidate)) { continue }
        if (-not (Test-Path $ConverterStamp)) {
            Write-Host '  MNNConvert has no revision stamp; rebuilding'
            return $null
        }
        $built = (Get-Content -LiteralPath $ConverterStamp -Raw).Trim()
        if ($built -eq $revision) { return $candidate }
        Write-Host "  MNNConvert was built from $built, modules/MNN is $revision; rebuilding"
        return $null
    }
    return $null
}

function Build-MnnConvert {
    if (-not (Test-Path (Join-Path $MnnSrc 'CMakeLists.txt'))) {
        throw "MNN sources are missing at $MnnSrc - run 'git submodule update --init --recursive'"
    }
    $revision = Get-MnnRevision
    if (-not $revision) {
        throw "Cannot determine the modules/MNN git revision; use a submodule checkout so the converter cache can be validated."
    }
    Write-Step "Building MNNConvert from modules/MNN @ $revision (one-off, several minutes)"
    # MNN_WIN_RUNTIME_MT must be ON here: with a static build its own CMakeLists
    # hard-errors otherwise, because the vendored protobuf does not support the
    # static-lib + dynamic-CRT combination.
    $generator = Get-VsGenerator
    if ($generator) {
        $cacheFile = Join-Path $ConverterDir 'CMakeCache.txt'
        if (Test-Path $cacheFile) {
            $cached = (Get-Content -LiteralPath $cacheFile |
                Select-String -Pattern '^CMAKE_GENERATOR:INTERNAL=(.+)$' |
                Select-Object -First 1)
            if ($cached -and $cached.Matches[0].Groups[1].Value -ne $generator) {
                Write-Host "  Converter cache uses '$($cached.Matches[0].Groups[1].Value)'; reconfiguring with '$generator'"
                Remove-Item -LiteralPath $ConverterDir -Recurse -Force
            }
        }
    }
    $configureArgs = @(
        '-S', $MnnSrc, '-B', $ConverterDir,
        '-DMNN_BUILD_CONVERTER=ON',
        '-DMNN_BUILD_SHARED_LIBS=OFF',
        '-DMNN_WIN_RUNTIME_MT=ON',
        '-DMNN_BUILD_TOOLS=OFF', '-DMNN_BUILD_TEST=OFF',
        '-DMNN_BUILD_DEMO=OFF', '-DMNN_BUILD_BENCHMARK=OFF',
        '-DCMAKE_BUILD_TYPE=Release'
    )
    if ($generator) { $configureArgs += @('-G', $generator, '-A', 'x64') }
    $configure = Invoke-Native cmake $configureArgs
    if ($configure.Output.Trim()) { Write-Host $configure.Output.TrimEnd() }
    if ($configure.Code -ne 0) { throw "cmake configure failed ($($configure.Code))" }

    $build = Invoke-Native cmake @('--build', $ConverterDir, '--config', 'Release', '--target', 'MNNConvert')
    if ($build.Code -ne 0) { throw "cmake build failed ($($build.Code))" }
    if ($build.Output.Trim()) { Write-Host $build.Output.TrimEnd() }
    Set-Content -LiteralPath $ConverterStamp -Value $revision -NoNewline
}

# --- Python, downloads, conversion, staging ---------------------------------

# The slicer and the ONNX checker are the only Python steps. Pick a CPython
# that already has onnx and numpy rather than failing halfway through a
# model regeneration.
function Resolve-PythonWithOnnx {
    $candidates = @(
        @{ Exe = 'py'; Args = @('-3.12') },
        @{ Exe = 'py'; Args = @('-3') },
        @{ Exe = 'python'; Args = @() }
    )
    foreach ($candidate in $candidates) {
        try {
            $probe = Invoke-Native $candidate.Exe ($candidate.Args + @('-c', 'import onnx, numpy'))
            if ($probe.Code -eq 0) { return $candidate }
        }
        catch { }
    }
    throw 'Model regeneration needs Python with the onnx and numpy packages (pip install onnx numpy).'
}

function Get-ModelCacheDir($repo) {
    $safe = $repo -replace '[^A-Za-z0-9._-]', '_'
    $dir = Join-Path $CacheDir $safe
    New-Item -ItemType Directory -Force $dir | Out-Null
    return $dir
}

function Get-HfFile($curl, $repo, $file) {
    $dir = Get-ModelCacheDir $repo
    $dest = Join-Path $dir $file
    if ((Test-Path $dest) -and ((Get-Item -LiteralPath $dest).Length -gt 0)) {
        Write-Host "  cached: $repo/$file"
        return $dest
    }
    $url = "https://huggingface.co/$repo/resolve/main/$file"
    $part = Join-Path $dir ('{0}.part.{1}.{2}' -f $file, $PID, [guid]::NewGuid().ToString('N'))
    Write-Host "  fetch:  $url"
    try {
        $download = Invoke-Native $curl @('-sSL', '--fail', '-o', $part, $url)
        if ($download.Code -ne 0) { throw "download failed: $url`n$($download.Output)" }
        if (-not (Test-Path $part) -or (Get-Item -LiteralPath $part).Length -eq 0) {
            throw "download produced an empty file: $url"
        }
        Move-Item -LiteralPath $part -Destination $dest -Force
    }
    finally {
        if (Test-Path $part) { Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue }
    }
    return $dest
}

function Test-Onnx($python, $path) {
    $probe = $python.Args + @(
        '-c',
        'import onnx, sys; onnx.checker.check_model(onnx.load(sys.argv[1]))',
        $path
    )
    $check = Invoke-Native $python.Exe $probe
    if ($check.Code -ne 0) {
        Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
        throw "Cached model failed ONNX validation and was removed; rerun to download it again: $path`n$($check.Output)"
    }
}

# Parses the `character_dict:` block out of PaddleOCR's inference.yml. Entries are
# plain YAML scalars, single-quoted when they would otherwise be ambiguous
# (`'!'`, `''''` for a literal apostrophe) and bare otherwise (`$`, `(`).
function Read-CharacterDict($ymlPath) {
    $lines = Get-Content -LiteralPath $ymlPath -Encoding UTF8
    $entries = [System.Collections.Generic.List[string]]::new()
    $inDict = $false
    foreach ($line in $lines) {
        if ($line -match '^\s*character_dict:\s*$') { $inDict = $true; continue }
        if (-not $inDict) { continue }
        if ($line -notmatch '^\s*-\s?') {
            # A non-list line ends the block.
            if ($line.Trim().Length -gt 0) { break }
            continue
        }
        $value = $line -replace '^\s*-\s?', ''
        if ($value.Length -ge 2 -and $value.StartsWith("'") -and $value.EndsWith("'")) {
            $value = $value.Substring(1, $value.Length - 2).Replace("''", "'")
        }
        elseif ($value.Length -ge 2 -and $value.StartsWith('"') -and $value.EndsWith('"')) {
            $value = $value.Substring(1, $value.Length - 2) -replace '\\(.)', '$1'
        }
        $entries.Add($value)
    }
    return $entries
}

# `$suffix` is empty for the shipped names, or `.fp32` / `.int8` / `.fp16`.
function Invoke-Convert($task, $variant, $source, $suffix) {
    $dst = Join-Path $StageOut "$task$suffix.mnn"
    $mnnArgs = @('-f', 'ONNX', '--modelFile', $source, '--MNNModel', $dst, '--bizCode', 'gr')
    switch ($variant) {
        'fp16' { $mnnArgs += '--fp16' }
        'int8' { $mnnArgs += @('--weightQuantBits', '8', '--weightQuantAsymmetric') }
    }

    Write-Host "  $task ($variant) -> $(Split-Path -Leaf $dst)"
    # Unique working directory per invocation: MNNConvert writes scratch data
    # named `.__convert_external_data.bin` in its current directory.
    Push-Location $StageDir
    try { $convert = Invoke-Native $MnnConvert $mnnArgs } finally { Pop-Location }
    if ($convert.Code -ne 0) { throw "MNNConvert failed for $task/$variant ($($convert.Code))`n$($convert.Output)" }
    if (-not (Test-Path $dst)) { throw "MNNConvert reported success but $dst is missing" }
    $sizeMb = [math]::Round((Get-Item -LiteralPath $dst).Length / 1MB, 2)
    Write-Host "    $sizeMb MB"
}

$converterMutex = [System.Threading.Mutex]::new($false, (Get-MnnConvertMutexName $ConverterDir))
$converterLocked = $false
try {
    try {
        $converterLocked = $converterMutex.WaitOne([TimeSpan]::FromMinutes(30))
    }
    catch [System.Threading.AbandonedMutexException] {
        $converterLocked = $true
        Write-Host '  recovered an abandoned MNNConvert mutex' -ForegroundColor Yellow
    }
    if (-not $converterLocked) { throw 'Timed out waiting for another MNNConvert build/conversion.' }

    # Recheck after acquiring: another invocation may have built this revision
    # while we waited. The lock stays held through the conversions so a
    # -RebuildConverter cannot replace the executable under a running convert.
    if ($RebuildConverter) { Build-MnnConvert }
    elseif (-not (Resolve-MnnConvert)) { Build-MnnConvert }
    $MnnConvert = Resolve-MnnConvert
    if (-not $MnnConvert) { throw "MNNConvert was not produced under $ConverterDir" }
    Write-Host "MNNConvert: $MnnConvert"

    New-Item -ItemType Directory -Force $StageOut, $CacheDir | Out-Null
    $curl = if (Get-Command 'curl.exe' -ErrorAction SilentlyContinue) { 'curl.exe' } else { 'curl' }
    $python = Resolve-PythonWithOnnx

    # --- 2. Download ---------------------------------------------------------

    $stages = @(
        @{ Task = 'det'; Repo = "PaddlePaddle/PP-OCRv6_${Tier}_det_onnx" },
        @{ Task = 'rec'; Repo = "PaddlePaddle/PP-OCRv6_${Tier}_rec_onnx" }
    )

    Write-Step "Downloading PP-OCRv6 $Tier weights"
    foreach ($stage in $stages) {
        $stage.Onnx = Get-HfFile $curl $stage.Repo 'inference.onnx'
        $stage.Yml = Get-HfFile $curl $stage.Repo 'inference.yml'
    }

    foreach ($stage in $stages) { Test-Onnx $python $stage.Onnx }

    # --- 3. Charset ----------------------------------------------------------

    Write-Step 'Extracting and validating the charset'
    $recStage = $stages | Where-Object { $_.Task -eq 'rec' }
    try {
        $dict = Read-CharacterDict $recStage.Yml
    }
    catch {
        Remove-Item -LiteralPath $recStage.Yml -Force -ErrorAction SilentlyContinue
        throw "Could not parse the recognition charset; the cached inference.yml was removed: $($recStage.Yml)"
    }
    if ($dict.Count -lt 100) {
        Remove-Item -LiteralPath $recStage.Yml -Force -ErrorAction SilentlyContinue
        throw "character_dict looked wrong: only $($dict.Count) entries parsed; the cached inference.yml was removed."
    }

    # Check the supported alphabets before converting either output set.
    $requiredLetters = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyząćęłńóśźżĄĆĘŁŃÓŚŹŻ'
    $optionalPunctuation = "‘’" + '„“”–—…'
    $charSet = [System.Collections.Generic.HashSet[string]]::new()
    foreach ($entry in $dict) { [void]$charSet.Add($entry) }

    $missingLetters = @($requiredLetters.ToCharArray() | Where-Object { -not $charSet.Contains([string]$_) })
    if ($missingLetters.Count -gt 0) {
        throw "Charset is missing Polish or English letters: $($missingLetters -join ' ')"
    }

    $missingPunctuation = @()
    foreach ($ch in $optionalPunctuation.ToCharArray()) {
        if (-not $charSet.Contains([string]$ch)) { $missingPunctuation += $ch }
    }
    if ($missingPunctuation.Count -gt 0) {
        Write-Host "  punctuation not in this charset (will be dropped, words unaffected): $($missingPunctuation -join ' ')" -ForegroundColor Yellow
    }
    else {
        Write-Host '  punctuation: ok'
    }

    $keysPath = Join-Path $StageOut 'keys.txt'
    $fullKeysPath = Join-Path $StageDir 'keys-full.txt'
    # No trailing newline handling games: one entry per line, UTF-8 without BOM,
    # in CTC label order. gr-ocr-engine prepends the blank and appends the space.
    [System.IO.File]::WriteAllLines($fullKeysPath, $dict, [System.Text.UTF8Encoding]::new($false))
    $recSource = $recStage.Onnx
    if ($FullCharset) {
        [System.IO.File]::WriteAllLines($keysPath, $dict, [System.Text.UTF8Encoding]::new($false))
        Write-Host "  wrote $($dict.Count) entries to keys.txt"
    }
    else {
        if (-not (Test-Path $KeepSet)) { throw "-KeepSet $KeepSet does not exist" }
        Write-Step "Slicing the recogniser head to $KeepSet"
        $latinOnnx = Join-Path $StageDir 'rec-latin.onnx'
        $latinKeys = Join-Path $StageDir 'keys-latin.txt'
        $slicerArgs = $python.Args + @(
            (Join-Path $PSScriptRoot 'slice-ocr-recognizer.py'),
            '--onnx', $recSource,
            '--full-keys', $fullKeysPath,
            '--keep-keys', $KeepSet,
            '--out-onnx', $latinOnnx,
            '--out-keys', $latinKeys,
            '--corpus', (Join-Path $RepoRoot 'tweaks'),
            '--required-letters', $requiredLetters,
            '--optional-punctuation', $optionalPunctuation
        )
        & $python.Exe @slicerArgs
        if ($LASTEXITCODE -ne 0) { throw "recogniser slicing failed ($LASTEXITCODE)" }
        $recSource = $latinOnnx
        Copy-Item -LiteralPath $latinKeys -Destination $keysPath -Force
        $keptCount = (Get-Content -LiteralPath $latinKeys).Count
        Write-Host "  wrote $keptCount Polish/English entries to keys.txt"
    }

    # --- 4. Convert into the staging directory -------------------------------

    $variants = @($Precision)
    foreach ($variant in $AlsoConvert) {
        if ($variant -ne $Precision -and $variant -notin $variants) { $variants += $variant }
    }
    Write-Step "Converting to MNN (shipped: $Precision)"
    foreach ($variant in $variants) {
        $suffix = if ($variant -eq $Precision) { '' } else { ".$variant" }
        Invoke-Convert 'det' $variant (($stages | Where-Object { $_.Task -eq 'det' }).Onnx) $suffix
        Invoke-Convert 'rec' $variant $recSource $suffix
    }

    $converterMutex.ReleaseMutex()
    $converterMutex.Dispose()
    $converterMutex = $null

    # --- 5. Validate and publish ---------------------------------------------
    Test-ModelSet $RepoRoot $StageOut
    Publish-ModelSet $StageOut $OutDir
}
finally {
    if ($converterMutex) {
        if ($converterLocked) { try { $converterMutex.ReleaseMutex() } catch { } }
        $converterMutex.Dispose()
    }
    Remove-Item -LiteralPath $StageDir -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Step 'Done'
Get-ChildItem $OutDir | Sort-Object Name | Format-Table Name, @{ N = 'MB'; E = { [math]::Round($_.Length / 1MB, 2) } }
