# Regression checks for the model-set publisher and validator.
# Run: powershell -NoProfile -ExecutionPolicy Bypass -File bin/test-ocr-model-set.ps1
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

. (Join-Path $PSScriptRoot 'ocr-model-set.ps1')

$repoRoot = Split-Path -Parent $PSScriptRoot
$converter = Join-Path $PSScriptRoot 'convert-ocr-models.ps1'
$tempRoot = Join-Path $repoRoot ('target/ocr-model-set-tests/' + [guid]::NewGuid().ToString('N'))
$failures = New-Object System.Collections.Generic.List[string]

function Check([string]$name, [bool]$ok, [string]$detail) {
    if ($ok) { Write-Host "PASS  $name $detail" -ForegroundColor Green }
    else { Write-Host "FAIL  $name $detail" -ForegroundColor Red; $failures.Add($name) }
}

function New-StagedSet([string]$dir, [string]$label) {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    Set-Content -LiteralPath (Join-Path $dir 'det.mnn') -Value $label -NoNewline
    Set-Content -LiteralPath (Join-Path $dir 'rec.mnn') -Value $label -NoNewline
    Set-Content -LiteralPath (Join-Path $dir 'keys.txt') -Value $label -NoNewline
}

New-Item -ItemType Directory -Force -Path $tempRoot | Out-Null
try {
    # 1. Relative paths resolve against the PowerShell location, not the process CWD.
    $location = Join-Path $tempRoot 'location'
    New-Item -ItemType Directory -Force -Path $location | Out-Null
    Push-Location $location
    try { $resolved = Resolve-OutputPath 'relative-models' (Get-Location).ProviderPath }
    finally { Pop-Location }
    Check 'relative path uses PowerShell location' `
        ($resolved -eq (Join-Path $location 'relative-models')) $resolved

    # 2. A managed directory is replaced.
    $stage = Join-Path $tempRoot 'stage'
    New-StagedSet $stage 'new'
    $managed = Join-Path $tempRoot 'managed'
    New-StagedSet $managed 'old'
    Publish-ModelSet $stage $managed
    Check 'managed destination publishes' ((Get-Content -LiteralPath (Join-Path $managed 'det.mnn') -Raw) -eq 'new') ''

    # 3. An unmanaged file is rejected before anything moves.
    $notes = Join-Path $tempRoot 'notes'
    New-StagedSet $notes 'old'
    Set-Content -LiteralPath (Join-Path $notes 'notes.txt') -Value 'keep me' -NoNewline
    $threw = $false
    try { Publish-ModelSet $stage $notes } catch { $threw = $true }
    Check 'unmanaged destination rejected' $threw ''
    Check 'unrelated note preserved' ((Get-Content -LiteralPath (Join-Path $notes 'notes.txt') -Raw) -eq 'keep me') ''
    Check 'unmanaged set untouched' ((Get-Content -LiteralPath (Join-Path $notes 'det.mnn') -Raw) -eq 'old') ''
    Check 'no transaction directories left' `
        ((-not (Test-Path -LiteralPath "$notes.previous")) -and (-not (Test-Path -LiteralPath "$notes.incoming"))) ''

    # 4. An existing standalone file is rejected, not replaced by a directory.
    $standalone = Join-Path $tempRoot 'standalone.txt'
    Set-Content -LiteralPath $standalone -Value 'keep file' -NoNewline
    $threw = $false
    try { Publish-ModelSet $stage $standalone } catch { $threw = $true }
    Check 'file destination rejected' $threw ''
    Check 'standalone file preserved' ((Get-Content -LiteralPath $standalone -Raw) -eq 'keep file') ''

    # 5. Publish itself resolves a relative destination against the PowerShell location.
    Push-Location $tempRoot
    try { Publish-ModelSet $stage 'relative-publish' }
    finally { Pop-Location }
    Check 'relative publish lands at the PowerShell location' `
        (Test-Path -LiteralPath (Join-Path $tempRoot 'relative-publish/keys.txt')) ''

    # 6. A retry recovers a previous set stranded by an interrupted new-style swap.
    $recover = Join-Path $tempRoot 'recover'
    New-StagedSet $recover 'previous'
    Move-Item -LiteralPath $recover -Destination "$recover.previous"
    Recover-ModelSetPublish $recover
    Check 'new-style backup recovered' ((Get-Content -LiteralPath (Join-Path $recover 'det.mnn') -Raw) -eq 'previous') ''

    # 7. Recover an old GUID-named backup without deleting sibling directories.
    $legacy = Join-Path $tempRoot 'legacy'
    New-StagedSet $legacy 'legacy'
    $legacyBackup = Join-Path $tempRoot ('.legacy.previous.' + [guid]::NewGuid().ToString('N'))
    Move-Item -LiteralPath $legacy -Destination $legacyBackup
    $legacyIncoming = Join-Path $tempRoot ('.legacy.incoming.' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $legacyIncoming | Out-Null
    Set-Content -LiteralPath (Join-Path $legacyIncoming 'keys.txt') -Value 'incoming' -NoNewline
    Recover-ModelSetPublish $legacy
    Check 'legacy backup recovered' ((Get-Content -LiteralPath (Join-Path $legacy 'det.mnn') -Raw) -eq 'legacy') ''
    Check 'legacy incoming left alone' (Test-Path -LiteralPath $legacyIncoming) ''

    # A similarly named sibling directory may contain unrelated files.
    $protected = Join-Path $tempRoot 'protected'
    New-Item -ItemType Directory -Path "$protected.incoming" | Out-Null
    $note = Join-Path "$protected.incoming" 'notes.txt'
    Set-Content -LiteralPath $note -Value 'keep me' -NoNewline
    $threw = $false
    try { Publish-ModelSet $stage $protected } catch { $threw = $true }
    Check 'unmanaged transaction directory rejected' $threw ''
    Check 'sibling notes preserved' ((Get-Content -LiteralPath $note -Raw) -eq 'keep me') ''

    # 8. A waiting publisher inherits an abandoned mutex and still publishes.
    $abandoned = Join-Path $tempRoot 'abandoned'
    New-StagedSet $abandoned 'old'
    $mutexName = Get-PublishMutexName $abandoned
    $childCode = "`$m=[System.Threading.Mutex]::new(`$false,'$mutexName'); [void]`$m.WaitOne(); Start-Sleep -Milliseconds 100; exit 0"
    $observer = [System.Threading.Mutex]::new($false, $mutexName)
    try {
        $child = Start-Process -FilePath 'powershell.exe' `
            -ArgumentList @('-NoProfile', '-Command', $childCode) -PassThru -WindowStyle Hidden
        $child.WaitForExit()
        Publish-ModelSet $stage $abandoned
    }
    finally { $observer.Dispose() }
    Check 'abandoned mutex recovered' ((Get-Content -LiteralPath (Join-Path $abandoned 'det.mnn') -Raw) -eq 'new') ''

    # 9. The smoke test rejects a same-size keys rotation and accepts the shipped set.
    $valid = Join-Path $repoRoot 'resources/ocr-models'
    $validOk = $true
    try { Test-ModelSet $repoRoot $valid }
    catch { $validOk = $false; Write-Host $_ }
    Check 'smoke accepts the shipped set' $validOk ''

    $rotated = Join-Path $tempRoot 'rotated'
    Copy-Item -LiteralPath $valid -Destination $rotated -Recurse
    $keys = @(Get-Content -LiteralPath (Join-Path $rotated 'keys.txt') -Encoding UTF8)
    $rotatedKeys = @($keys[1..($keys.Count - 1)]) + $keys[0]
    [System.IO.File]::WriteAllLines((Join-Path $rotated 'keys.txt'), $rotatedKeys, [System.Text.UTF8Encoding]::new($false))
    $rejected = $false
    try { Test-ModelSet $repoRoot $rotated }
    catch { $rejected = $true; Write-Host $_ }
    Check 'smoke rejects rotated keys' $rejected ''

    # 10. The converter itself resolves a relative -OutDir against the PowerShell location.
    Push-Location $tempRoot
    try { & $converter -OutDir 'relative-converter' | Out-Host; $converterExit = $LASTEXITCODE }
    finally { Pop-Location }
    Check 'converter relative -OutDir' `
        (($converterExit -eq 0) -and (Test-Path -LiteralPath (Join-Path $tempRoot 'relative-converter/keys.txt'))) `
        "exit=$converterExit"
}
finally {
    Set-Location $repoRoot
    Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
}

if ($failures.Count -gt 0) {
    Write-Host "FAILURES: $($failures -join ', ')" -ForegroundColor Red
    exit 1
}
Write-Host 'all model-set checks passed' -ForegroundColor Green
