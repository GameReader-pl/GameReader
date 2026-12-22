#Requires -Version 7
# CI only verifies versions. Use -UpdateVersion locally before committing a release.
param(
    [string] $Tag,
    [switch] $UpdateVersion
)

$ErrorActionPreference = 'Stop'
Push-Location "$PSScriptRoot/.."
try {
    $base = (Get-Content crates/gr-tauri/tauri.conf.json -Raw | ConvertFrom-Json).version
    if ($UpdateVersion -and !$Tag) { throw 'Updating the version requires an explicit tag.' }
    if (!$Tag) { $Tag = "v$base" }
    if ($Tag -cnotmatch '\Av([1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,4})\z' -or
        [int]$Matches[1] -gt 255 -or [int]$Matches[2] -gt 255 -or [int]$Matches[3] -gt 65535) {
        throw "Expected a stable vMAJOR.MINOR.PATCH tag within Windows installer limits, got '$Tag'."
    }
    $version = $Tag.Substring(1)
    if (!$UpdateVersion -and $version -cne $base) {
        throw "Tag $Tag does not match the checked-in app version $base. Update the version before tagging."
    }
    $heading = Select-String -Path CHANGELOG.md -Pattern '^##\s+\[?([0-9]+\.[0-9]+\.[0-9]+)\]?(?:\s|$)' | Select-Object -First 1
    if (!$heading -or $heading.Matches[0].Groups[1].Value -cne $version) {
        throw "The newest numbered CHANGELOG.md entry must be $version."
    }
    $null = & "$PSScriptRoot/release-notes.ps1" -Version $version

    $windows = Get-Content crates/gr-tauri/tauri.windows.conf.json -Raw | ConvertFrom-Json
    $endpoint = 'https://github.com/GameReader-pl/GameReader/releases/latest/download/latest.json'
    if (@($windows.plugins.updater.endpoints).Count -ne 1 -or $windows.plugins.updater.endpoints[0] -cne $endpoint) {
        throw "The updater must point at $endpoint."
    }
    $key = $windows.plugins.updater.pubkey
    if (!$key -or $key -like 'REPLACE_WITH_*') {
        throw 'Set the updater public key in tauri.windows.conf.json before releasing. See docs/releasing.md.'
    }
    $public = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($key))
    if ($public -cnotmatch '\Auntrusted comment: [^\r\n]+\r?\nRW[Q-T][A-Za-z0-9+/]{53}\s*\z') {
        throw 'Expected a Tauri minisign public key.'
    }

    # Replace only the declared app versions. Preserve formatting and dependency versions.
    $files = [ordered]@{
        'package.json'                    = '(?m)^  "version": "'
        'package-lock.json'               = '(?m)^  "version": "|^    "": \{\r?\n      "name": "gamereader",\r?\n      "version": "'
        'crates/gr-tauri/tauri.conf.json' = '(?m)^  "version": "'
        'crates/gr-tauri/Cargo.toml'      = '(?m)^version = "'
        'Cargo.lock'                      = '(?m)^name = "gr-tauri"\r?\nversion = "'
    }
    $pending = @{}
    foreach ($path in $files.Keys) {
        $contents = Get-Content -LiteralPath $path -Raw
        $pattern = [regex]("(?m)($($files[$path]))" + [regex]::Escape($base) + '(?=")')
        $expected = if ($path -eq 'package-lock.json') { 2 } else { 1 }
        if ($pattern.Matches($contents).Count -ne $expected) {
            throw "$path does not match the development version $base."
        }
        $pending[$path] = $pattern.Replace($contents, { param($match) $match.Groups[1].Value + $version })
    }
    if ($UpdateVersion) {
        foreach ($path in $pending.Keys) {
            Set-Content -LiteralPath $path -Value $pending[$path] -NoNewline -Encoding utf8NoBOM
        }
    }
    Write-Output $version
} finally {
    Pop-Location
}
