[CmdletBinding()]
param(
    [switch]$SkipLatestCheck,
    [switch]$Json
)

$ErrorActionPreference = "Stop"

$WorkspaceRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$UserAgent = "gr2-dependency-checker"

function To-Version {
    param([string]$v)
    if ([string]::IsNullOrWhiteSpace($v)) { return $null }
    $clean = ($v -replace '-.*$', '').Trim()
    if ($clean -match '^(\d+)\.(\d+)$') { $clean = "$($Matches[1]).$($Matches[2]).0" }
    elseif ($clean -match '^(\d+)$')    { $clean = "$($Matches[1]).0.0" }
    try { return [version]$clean } catch { return $null }
}

function Write-Section {
    param([string]$Message)
    if (-not $Json) {
        Write-Host ""
        Write-Host $Message -ForegroundColor Cyan
    }
}

if (-not $Json) {
    Write-Host "Scanning Cargo.toml files in $WorkspaceRoot..." -ForegroundColor Gray
}

$tomlFiles = Get-ChildItem -Path $WorkspaceRoot -Recurse -Filter Cargo.toml -File |
    Where-Object { $_.FullName -notmatch '[\\/](target|\.git)[\\/]' }
if (-not $Json) { Write-Host "Found $($tomlFiles.Count) Cargo.toml files." -ForegroundColor Gray }

$depRegex = [regex]'^\s*([a-zA-Z][a-zA-Z0-9_-]*)\s*=\s*(?:"([^"]+)"|\{\s*version\s*=\s*"([^"]+)"[^}]*\})'

$allDeps = [ordered]@{}
foreach ($toml in $tomlFiles) {
    $relPath = $toml.FullName.Substring($WorkspaceRoot.Length + 1).Replace('\', '/')
    $section = ""
    foreach ($line in (Get-Content -LiteralPath $toml.FullName -Encoding UTF8)) {
        if ($line -match '^\s*\[(.*?)\]\s*$') {
            $section = $Matches[1].Trim()
            continue
        }
        if ($section -notin @("dependencies", "dev-dependencies", "build-dependencies", "workspace.dependencies")) { continue }
        if ($line -match $depRegex) {
            $name = $Matches[1]
            $version = if ($Matches[2]) { $Matches[2] } else { $Matches[3] }
            if ($line -match '\bpath\s*=') { continue }
            if ($line -match '\bgit\s*=')  { continue }
            if (-not $allDeps.Contains($name)) { $allDeps[$name] = [ordered]@{} }
            if (-not $allDeps[$name].Contains($version)) { $allDeps[$name][$version] = [System.Collections.Generic.HashSet[string]]::new() }
            [void]$allDeps[$name][$version].Add($relPath)
        }
    }
}

$duplicates = @()
foreach ($k in $allDeps.Keys) {
    if ($allDeps[$k].Count -gt 1) {
        $entry = [PSCustomObject]@{ name = $k; versions = @() }
        foreach ($v in $allDeps[$k].Keys) {
            $entry.versions += [PSCustomObject]@{
                version = $v
                files   = @($allDeps[$k][$v] | Sort-Object)
            }
        }
        $duplicates += $entry
    }
}

Write-Section "== Duplicate version requirements =="
if ($duplicates.Count -eq 0) {
    Write-Host "[OK] No duplicate version requirements across the workspace." -ForegroundColor Green
} else {
    Write-Host "[!] $($duplicates.Count) package(s) have multiple version requirements:" -ForegroundColor Yellow
    foreach ($d in ($duplicates | Sort-Object name)) {
        Write-Host "  $($d.name):" -ForegroundColor Yellow
        foreach ($v in $d.versions) {
            $files = ($v.files) -join ", "
            Write-Host ("    {0,-25}  in: {1}" -f "`"$($v.version)`"", $files) -ForegroundColor Yellow
        }
    }
}

$latestEntries = @{}
$unresolved = @()
if (-not $SkipLatestCheck) {
    Write-Section "== Latest version on crates.io =="

    $jobs = @()
    $maxConcurrent = 8

    foreach ($crate in ($allDeps.Keys | Sort-Object)) {
        $j = Start-Job -ScriptBlock {
            param($n, $ua)
            try {
                $resp = Invoke-RestMethod -Uri "https://crates.io/api/v1/crates/$n" -Headers @{ "User-Agent" = $ua } -TimeoutSec 20
                $latest = $resp.crate.max_stable_version
                if ([string]::IsNullOrWhiteSpace($latest)) { $latest = $resp.crate.newest_version }
                return [PSCustomObject]@{ Name = $n; Latest = $latest }
            } catch {
                return [PSCustomObject]@{ Name = $n; Latest = $null }
            }
        } -ArgumentList $crate, $UserAgent
        $jobs += $j

        if ($jobs.Count -ge $maxConcurrent) {
            $done = $jobs | Wait-Job -Any -Timeout 60
            if ($null -ne $done) {
                $jobs = @($jobs | Where-Object { $_.Id -ne $done.Id })
                $r = Receive-Job -Job $done
                Remove-Job -Job $done -Force
                $latestEntries[$r.Name] = $r.Latest
                if ($null -eq $r.Latest) { $unresolved += $r.Name }
            } else {
                foreach ($j2 in $jobs) { Remove-Job -Job $j2 -Force }
                $jobs = @()
            }
        }
    }

    foreach ($j in $jobs) {
        $done = $j | Wait-Job -Timeout 60
        if ($done) {
            $r = Receive-Job -Job $done
            Remove-Job -Job $done -Force
            $latestEntries[$r.Name] = $r.Latest
            if ($null -eq $r.Latest) { $unresolved += $r.Name }
        } else {
            Remove-Job -Job $j -Force
        }
    }
}

$newer = @()
foreach ($crate in $allDeps.Keys) {
    $latest = $latestEntries[$crate]
    if (-not $latest) { continue }
    $latestV = To-Version $latest
    if ($null -eq $latestV) { continue }
    $maxPinned = $null
    foreach ($req in $allDeps[$crate].Keys) {
        $matches = [regex]::Matches($req, '\d+\.\d+\.\d+|\d+\.\d+|\d+')
        foreach ($m in $matches) {
            $v = To-Version $m.Value
            if ($null -ne $v -and ($null -eq $maxPinned -or $v -gt $maxPinned)) { $maxPinned = $v }
        }
    }
    if ($null -ne $maxPinned -and $latestV -gt $maxPinned) {
        $newer += [PSCustomObject]@{
            name    = $crate
            current = "$maxPinned"
            latest  = $latest
        }
    }
}

if (-not $SkipLatestCheck) {
    if ($newer.Count -eq 0) {
        Write-Host "[OK] All tracked dependencies are at the latest version." -ForegroundColor Green
    } else {
        Write-Host "[!] Newer versions available on crates.io:" -ForegroundColor Yellow
        $nameW = ($newer | ForEach-Object { $_.name.Length } | Measure-Object -Maximum).Maximum
        foreach ($n in ($newer | Sort-Object name)) {
            Write-Host ("  {0,-$nameW}  current: {1,-10}  latest: {2}" -f $n.name, $n.current, $n.latest) -ForegroundColor Yellow
        }
    }
}

if ($unresolved.Count -gt 0 -and -not $Json) {
    Write-Host ""
    Write-Host "[i] Could not resolve latest version for $($unresolved.Count) crate(s)" -ForegroundColor DarkGray
    foreach ($c in ($unresolved | Select-Object -First 10)) { Write-Host "  - $c" -ForegroundColor DarkGray }
    if ($unresolved.Count -gt 10) { Write-Host "  ... and $($unresolved.Count - 10) more" -ForegroundColor DarkGray }
}

$exitCode = 0
if ($duplicates.Count -gt 0) { $exitCode = 1 }
if (($newer.Count -gt 0) -and $exitCode -eq 0) { $exitCode = 1 }

if (-not $Json) {
    Write-Host ""
    Write-Host "== Summary ==" -ForegroundColor Cyan
    Write-Host "  Tracked external crates:        $($allDeps.Count)"
    Write-Host "  Duplicate version requirements: $($duplicates.Count)"
    Write-Host "  Newer versions available:       $($newer.Count)"
    if ($exitCode -eq 0) {
        Write-Host "Result: OK" -ForegroundColor Green
    } else {
        Write-Host "Result: issues found" -ForegroundColor Yellow
    }
}

if ($Json) {
    [PSCustomObject]@{
        workspace  = $WorkspaceRoot
        total      = $allDeps.Count
        duplicates = $duplicates
        newer      = $newer
        unresolved = $unresolved
    } | ConvertTo-Json -Depth 6
}

exit $exitCode
