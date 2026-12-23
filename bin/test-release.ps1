#Requires -Version 7
# Offline release rehearsal. Requires bun install and minisign on PATH.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/..").Path
$fixture = New-Item -ItemType Directory -Path "$root/target/release-test/$([guid]::NewGuid())"
$cli = "$root/node_modules/@tauri-apps/cli/tauri.js"
function Assert-Rejected([scriptblock] $Run, [string] $Reason) {
    try { & $Run } catch {
        if ($_.Exception.Message -like "*$Reason*") { return }
        throw
    }
    throw "Expected a rejection containing '$Reason'."
}

Push-Location $fixture
try {
    New-Item -ItemType Directory -Path bin, crates/gr-tauri, packages/nsis, packages/msi | Out-Null
    Copy-Item "$root/bin/*release*.ps1", "$root/bin/make-update-manifest.ps1", "$root/bin/set-test-updater-key.ps1" bin
    Copy-Item "$root/package*.json", "$root/Cargo.lock" .
    Copy-Item "$root/crates/gr-tauri/tauri*.json", "$root/crates/gr-tauri/Cargo.toml" crates/gr-tauri
    $version = '3.12.45'
    $tag = "v$version"
    $base = (Get-Content package.json -Raw | ConvertFrom-Json).version
    @"
# Lista zmian
## [3.12.45] - 2026-12-17
### Poprawki
- Działa dźwięk.
## 3.12.4
- Starsza zmiana.
"@ | Set-Content CHANGELOG.md

    foreach ($bad in 'v03.12.45', 'v3.12.45-rc1', 'V3.12.45', 'v256.1.1', 'v3.256.1', 'v3.12.65536') {
        Assert-Rejected { ./bin/check-release.ps1 -Tag $bad } 'stable'
    }
    Assert-Rejected { ./bin/release-notes.ps1 -Version 3.12.5 } 'Polish bullet'
    Assert-Rejected { ./bin/check-release.ps1 -Tag $tag } 'checked-in app version'
    Assert-Rejected { ./bin/check-release.ps1 } 'newest numbered'
    if ((Get-Content package.json -Raw | ConvertFrom-Json).version -ne $base) { throw 'Preflight changed package.json.' }
    ./bin/check-release.ps1 -Tag $tag -UpdateVersion | Out-Null
    if ((./bin/check-release.ps1) -ne $version) { throw 'Version update failed.' }
    Assert-Rejected { ./bin/check-release.ps1 -Tag v3.12.4 } 'checked-in app version'
    $cargo = Get-Content crates/gr-tauri/Cargo.toml -Raw
    try {
        $cargo.Replace('version = "3.12.45"', 'version = "3.12.44"') | Set-Content crates/gr-tauri/Cargo.toml
        Assert-Rejected { ./bin/check-release.ps1 -Tag $tag } 'crates/gr-tauri/Cargo.toml'
    } finally {
        Set-Content crates/gr-tauri/Cargo.toml -Value $cargo -NoNewline
    }
    $config = 'crates/gr-tauri/tauri.windows.conf.json'
    $windows = Get-Content $config -Raw | ConvertFrom-Json
    $windows.plugins.updater.pubkey = 'REPLACE_WITH_TEST_KEY'
    $windows | ConvertTo-Json -Depth 10 | Set-Content $config
    Assert-Rejected { ./bin/check-release.ps1 -Tag $tag } 'public key'

    # Keep the throwaway key independent of any signing environment.
    node $cli signer generate --ci -w fixture.key *> $null
    if ($LASTEXITCODE) { throw 'Test key generation failed.' }
    $event = $env:GITHUB_EVENT_NAME
    try {
        $env:GITHUB_EVENT_NAME = 'push'
        Assert-Rejected { ./bin/set-test-updater-key.ps1 -PublicKey fixture.key.pub } 'restricted'
        $env:GITHUB_EVENT_NAME = 'pull_request'
        ./bin/set-test-updater-key.ps1 -PublicKey fixture.key.pub
    } finally {
        $env:GITHUB_EVENT_NAME = $event
    }
    $windows = Get-Content $config -Raw | ConvertFrom-Json
    $endpoint = $windows.plugins.updater.endpoints[0]
    $windows.plugins.updater.endpoints[0] = 'https://example.invalid/latest.json'
    $windows | ConvertTo-Json -Depth 10 | Set-Content $config
    Assert-Rejected { ./bin/check-release.ps1 -Tag $tag } 'updater must point'
    $windows.plugins.updater.endpoints[0] = $endpoint
    $windows | ConvertTo-Json -Depth 10 | Set-Content $config
    if ((./bin/check-release.ps1 -Tag $tag) -ne $version) { throw 'Incorrect release version.' }
    # Exercise remote checks offline with the same TSV shape returned by gh.
    function gh {
        if ($args[0] -ne 'api') { throw 'Unexpected GitHub command.' }
        if ($args[1] -like '*/commits/*') { return $remoteHead }
        "v3.12.44`tfalse`tfalse"
        "v3.12.46`ttrue`tfalse"
        "v4.0.0`tfalse`ttrue"
    }
    $remoteHead = git rev-parse HEAD
    ./bin/check-release-target.ps1 -Version $version
    Assert-Rejected { ./bin/check-release-target.ps1 -Version 3.12.43 } 'higher version'
    Assert-Rejected { ./bin/check-release-target.ps1 -Version 3.12.46 } 'already exists'
    $remoteHead = 'moved'
    Assert-Rejected { ./bin/check-release-target.ps1 -Version $version } 'no longer points'

    $installer = "packages/nsis/GameReader_${version}_x64-setup.exe"
    'test installer' | Set-Content $installer
    node $cli signer sign -f fixture.key --app-version $version $installer *> $null
    if ($LASTEXITCODE) { throw 'Test signing failed.' }
    New-Item -ItemType Directory -Path store | Out-Null
    'test application' | Set-Content store/GameReader.exe
    '<BlockMap/>' | Set-Content store/AppxBlockMap.xml
    @"
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10">
  <Identity Name="GameReader.pl.GameReader" ProcessorArchitecture="x64" Version="$version.0" />
  <Applications><Application Executable="GameReader.exe" /></Applications>
</Package>
"@ | Set-Content store/AppxManifest.xml
    $msix = Join-Path $fixture.FullName 'packages/msi/GameReader.msix'
    [IO.Compression.ZipFile]::CreateFromDirectory((Resolve-Path store).Path, $msix)
    Assert-Rejected { ./bin/check-release-msix.ps1 -Path $msix -Version 3.12.44 } 'MSIX version'
    'test flatpak' | Set-Content packages/GameReader.flatpak
    # Rehearse the public download URL even on a private checkout or a fork.
    $server = $env:GITHUB_SERVER_URL
    $repository = $env:GITHUB_REPOSITORY
    try {
        $env:GITHUB_SERVER_URL = 'https://github.com'
        $env:GITHUB_REPOSITORY = 'GameReader-pl/GameReader'
        ./bin/publish-release.ps1 -Version $version
    } finally {
        $env:GITHUB_SERVER_URL = $server
        $env:GITHUB_REPOSITORY = $repository
    }
    $manifest = Get-Content packages/release/latest.json -Raw | ConvertFrom-Json
    $update = $manifest.platforms.'windows-x86_64-nsis'
    $expectedUrl = "https://github.com/GameReader-pl/GameReader/releases/download/$tag/$(Split-Path $installer -Leaf)"
    if ($manifest.version -ne $version -or $update.url -cne $expectedUrl -or
        $update.signature -ne (Get-Content "$installer.sig" -Raw).Trim() -or
        $manifest.notes -cne "Poprawki`n- Działa dźwięk.") { throw 'Invalid update manifest.' }
    $notes = Get-Content packages/release/notes.md -Raw
    if ($notes -notmatch '### Poprawki' -or $notes -match 'Starsza zmiana' -or
        (Get-Content packages/release/SHA256SUMS).Count -ne 5) { throw 'Invalid release download list or notes.' }
    Add-Content CHANGELOG.md "## $version`n- Druga sekcja."
    Assert-Rejected { ./bin/release-notes.ps1 -Version $version } 'Duplicate'
    Write-Host 'Release rehearsal passed.'
} finally {
    Pop-Location
    if ($fixture.Parent.FullName -eq (Resolve-Path "$root/target/release-test").Path) {
        Remove-Item -LiteralPath $fixture.FullName -Recurse -Force
    }
}
