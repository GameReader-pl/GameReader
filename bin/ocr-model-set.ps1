# Shared model-set publishing and validation helpers for bin/convert-ocr-models.ps1.
# Dot-sourced by the converter and by bin/test-ocr-model-set.ps1.

# Native tools write progress and warnings to stderr. PowerShell 5.1 turns that
# into terminating errors under `ErrorActionPreference = 'Stop'`, so every native
# call goes through here with stderr captured instead of thrown.
function Invoke-Native {
    param(
        [Parameter(Mandatory)][string]$Exe,
        [Parameter(Mandatory)][string[]]$Arguments
    )
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $output = & $Exe @Arguments 2>&1 | Out-String
        $code = $LASTEXITCODE
    }
    finally { $ErrorActionPreference = $previous }
    return [pscustomobject]@{ Code = $code; Output = $output }
}

function Get-PathHash([string]$path) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = $sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($path.ToLowerInvariant()))
        return ([BitConverter]::ToString($bytes)).Replace('-', '').ToLowerInvariant()
    }
    finally { $sha.Dispose() }
}

function Get-PublishMutexName([string]$outDir) {
    $absolute = [System.IO.Path]::GetFullPath($outDir)
    return 'GameReaderOcrPublish_' + (Get-PathHash $absolute)
}

function Get-MnnConvertMutexName([string]$converterDir) {
    $absolute = [System.IO.Path]::GetFullPath($converterDir)
    return 'GameReaderMnnConvert_' + (Get-PathHash $absolute)
}

# Relative paths resolve against the caller's PowerShell location, not the
# process working directory (Push-Location does not change the latter).
function Resolve-OutputPath([string]$path, [string]$basePath) {
    if ([System.IO.Path]::IsPathRooted($path)) { return [System.IO.Path]::GetFullPath($path) }
    return [System.IO.Path]::GetFullPath((Join-Path $basePath $path))
}

function Get-ManagedModelFileNames {
    $names = @('det.mnn', 'rec.mnn', 'keys.txt')
    foreach ($precision in @('fp32', 'fp16', 'int8')) {
        $names += "det.$precision.mnn"
        $names += "rec.$precision.mnn"
    }
    return $names
}

# A destination may be absent or contain only files this converter owns. Anything
# else is rejected before a transaction directory is created or a file is moved.
function Assert-ManagedModelDir([string]$outDir) {
    if (-not (Test-Path -LiteralPath $outDir)) { return }
    $item = Get-Item -LiteralPath $outDir -Force
    if (-not $item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Destination '$outDir' must be a regular model-set directory."
    }
    $allowed = Get-ManagedModelFileNames
    $unexpected = @(Get-ChildItem -LiteralPath $outDir -Force | Where-Object {
        $_.PSIsContainer -or ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -or ($allowed -notcontains $_.Name)
    })
    if ($unexpected.Count -gt 0) {
        $names = ($unexpected | ForEach-Object { $_.Name }) -join ', '
        throw "Destination '$outDir' contains files not managed by the converter: $names. Use a dedicated model directory."
    }
}

# Recovers the deterministic .previous/.incoming transaction directories left by
# an interrupted publish. Runs under the publish mutex, including when WaitOne
# inherited an abandoned mutex from a killed publisher.
function Recover-ModelSetPublish([string]$outDir) {
    $backup = "$outDir.previous"
    $incoming = "$outDir.incoming"
    $parent = Split-Path -Parent $outDir
    $leaf = Split-Path -Leaf $outDir
    Assert-ManagedModelDir $outDir
    Assert-ManagedModelDir $incoming
    Assert-ManagedModelDir $backup

    if (Test-Path -LiteralPath $incoming) {
        Remove-Item -LiteralPath $incoming -Recurse -Force
    }
    if (Test-Path -LiteralPath $backup) {
        if (Test-Path -LiteralPath $outDir) {
            Remove-Item -LiteralPath $backup -Recurse -Force
        }
        else {
            Move-Item -LiteralPath $backup -Destination $outDir
            Write-Host "  recovered the previous model set from '$backup'" -ForegroundColor Yellow
        }
    }

    # Older conversions left GUID-named backups. Restore a complete set only
    # when the destination is missing. Leave other sibling directories alone.
    if (Test-Path -LiteralPath $outDir) { return }
    $legacyName = '^\.' + [regex]::Escape($leaf) + '\.previous\.[0-9a-f]{32}$'
    $legacyBackups = @(Get-ChildItem -LiteralPath $parent -Force -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match $legacyName } | Sort-Object LastWriteTime -Descending)
    foreach ($candidate in $legacyBackups) {
        try { Assert-ManagedModelDir $candidate.FullName } catch { continue }
        $missing = @('det.mnn', 'rec.mnn', 'keys.txt' | Where-Object {
            -not (Test-Path -LiteralPath (Join-Path $candidate.FullName $_) -PathType Leaf)
        })
        if ($missing.Count -gt 0) { continue }
        Move-Item -LiteralPath $candidate.FullName -Destination $outDir
        Write-Host "  recovered the previous model set from '$($candidate.Name)'" -ForegroundColor Yellow
        return
    }
}

# Publishes only converter-owned files. The destination is swapped on the same
# volume; the previous directory stays under .previous until the new one is in
# place, and a retry recovers it when the swap was interrupted.
function Publish-ModelSet([string]$stageOut, [string]$outDir) {
    $base = (Get-Location).ProviderPath
    if (-not $base) { $base = (Get-Location).Path }
    $outDir = Resolve-OutputPath $outDir $base
    if ($outDir -eq [IO.Path]::GetPathRoot($outDir)) {
        throw 'The model destination must be a dedicated directory.'
    }
    $outDir = $outDir.TrimEnd([char[]]@('\', '/'))
    $backup = "$outDir.previous"
    $incoming = "$outDir.incoming"
    $mutex = [System.Threading.Mutex]::new($false, (Get-PublishMutexName $outDir))
    $acquired = $false
    $createdIncoming = $false
    try {
        try {
            $acquired = $mutex.WaitOne([TimeSpan]::FromMinutes(15))
        }
        catch [System.Threading.AbandonedMutexException] {
            $acquired = $true
            Write-Host '  recovered an abandoned publish mutex' -ForegroundColor Yellow
        }
        if (-not $acquired) {
            throw 'Timed out waiting for another conversion to publish this model set.'
        }

        Recover-ModelSetPublish $outDir
        Write-Host "  publishing the model set to $outDir"

        New-Item -ItemType Directory -Path $incoming | Out-Null
        $createdIncoming = $true
        foreach ($name in (Get-ManagedModelFileNames)) {
            $src = Join-Path $stageOut $name
            if (Test-Path -LiteralPath $src -PathType Leaf) {
                Copy-Item -LiteralPath $src -Destination (Join-Path $incoming $name) -Force
            }
        }
        foreach ($name in @('det.mnn', 'rec.mnn', 'keys.txt')) {
            if (-not (Test-Path -LiteralPath (Join-Path $incoming $name))) {
                throw "Staged model set is missing $name"
            }
        }

        if (Test-Path -LiteralPath $outDir) { Move-Item -LiteralPath $outDir -Destination $backup }
        try {
            Move-Item -LiteralPath $incoming -Destination $outDir
        }
        catch {
            if ((Test-Path -LiteralPath $backup) -and -not (Test-Path -LiteralPath $outDir)) {
                Move-Item -LiteralPath $backup -Destination $outDir
            }
            throw
        }
        if (Test-Path -LiteralPath $backup) {
            Remove-Item -LiteralPath $backup -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    finally {
        if ($createdIncoming -and (Test-Path -LiteralPath $incoming)) {
            Remove-Item -LiteralPath $incoming -Recurse -Force -ErrorAction SilentlyContinue
        }
        if ($acquired) { try { $mutex.ReleaseMutex() } catch { } }
        $mutex.Dispose()
    }
}

# Real recognition on known Polish and English samples. The CER bound rejects a
# same-size but rotated keys.txt, which a "some text was produced" check cannot.
# The executable is built by Cargo so a stale engine_bench binary from an older
# runtime cannot validate a different model set.
function Test-ModelSet([string]$repoRoot, [string]$dir) {
    $datasets = 'tweaks/gta3de,crates/gr-ocr-engine/tests/fixtures/validation-en'
    $benchArgs = @(
        '--threads', '4', '--precision', 'low', '--iter', '1', '--warmup', '0',
        '--datasets', $datasets, '--models', $dir
    )
    $cargoArgs = @(
        'run', '--release', '--locked', '-p', 'gr-ocr-engine', '--features', 'mnn',
        '--example', 'engine_bench', '--'
    ) + $benchArgs
    Write-Host '  smoke-testing the staged model set (Polish + English samples)'
    Push-Location $repoRoot
    try { $smoke = Invoke-Native cargo $cargoArgs } finally { Pop-Location }
    if ($smoke.Code -ne 0) {
        throw "Model smoke test failed to run ($($smoke.Code)):`n$($smoke.Output)"
    }
    $match = [regex]::Match($smoke.Output, 'CER ([0-9]+\.[0-9]+)')
    if (-not $match.Success) {
        throw "Model smoke test printed no CER:`n$($smoke.Output)"
    }
    $cer = [double]$match.Groups[1].Value
    if ($cer -gt 0.01) {
        throw "Model smoke test CER $cer exceeds 0.01 on the Polish/English validation samples:`n$($smoke.Output)"
    }
}
