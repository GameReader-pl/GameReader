#Requires -Version 7
# Only the final workflow job has permission to create a release.
param(
    [Parameter(Mandatory)] [version] $Version,
    [switch] $Publish
)

$ErrorActionPreference = 'Stop'
$tag = "v$Version"
if ($Publish -and ($env:GITHUB_REPOSITORY -ine 'GameReader-pl/GameReader' -or
    $env:GITHUB_EVENT_NAME -cne 'push' -or $env:GITHUB_REF -cne "refs/tags/$tag")) {
    throw 'Publication requires a matching GameReader-pl/GameReader tag push.'
}
$installer = "GameReader_${Version}_x64-setup.exe"
$store = "GameReader_${Version}_x64-store-unsigned.msix"
$linux = "GameReader_${Version}_x86_64.flatpak"
$assets = [ordered]@{
    "nsis/$installer"     = $installer
    "nsis/$installer.sig" = "$installer.sig"
    'msi/GameReader.msix' = $store
    'GameReader.flatpak'  = $linux
}
$dir = New-Item -ItemType Directory -Path 'packages/release'
foreach ($path in $assets.Keys) {
    $file = Get-Item -LiteralPath "packages/$path"
    if (!$file.Length) { throw "Empty package file: $path" }
    Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $dir $assets[$path])
}

$body = & "$PSScriptRoot/release-notes.ps1" -Version $Version -Markdown
$notes = & "$PSScriptRoot/release-notes.ps1" -Version $Version
$url = "$env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/releases/download/$tag/$installer"
Push-Location $dir
try {
    & "$PSScriptRoot/check-release-msix.ps1" -Path $store -Version $Version
    # Tauri wraps both minisign files in base64. Verify the actual download
    # against the embedded key, including the version bound by requireSignedVersion.
    $windows = Get-Content "$PSScriptRoot/../crates/gr-tauri/tauri.windows.conf.json" -Raw | ConvertFrom-Json
    $signature = [Convert]::FromBase64String((Get-Content "$installer.sig" -Raw))
    [IO.File]::WriteAllBytes("$dir/update.pub", [Convert]::FromBase64String($windows.plugins.updater.pubkey))
    [IO.File]::WriteAllBytes("$dir/update.minisig", $signature)
    minisign -Vm $installer -x update.minisig -p update.pub
    if ($LASTEXITCODE -ne 0) { throw 'The installer signature does not match the updater key.' }
    $comment = ([Text.Encoding]::UTF8.GetString($signature) -split '\r?\n')[2]
    if (($comment -split '\t') -cnotcontains "version:$Version") {
        throw "The signed installer does not declare version $Version."
    }

    & "$PSScriptRoot/make-update-manifest.ps1" -Installer $installer -Version $Version -DownloadUrl $url -Notes $notes
    $files = @($assets.Values) + 'latest.json'
    $files | ForEach-Object {
        $hash = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $_"
    } | Set-Content SHA256SUMS -Encoding ascii

    @"
$body

### Pobieranie

- **Windows 10 i 11 (x64)** — [Pobierz instalator EXE]($url). Instalacja wymaga uprawnień administratora.
- **Linux (x86-64)** — [Pobierz pakiet Flatpak]($env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/releases/download/$tag/$linux). Ta wersja obsługuje tylko OCR.
- Plik MSIX to niepodpisany pakiet do publikacji w Microsoft Store. Aby zainstalować GameReader w systemie Windows, wybierz EXE.
"@ | Set-Content notes.md -Encoding utf8NoBOM

    if ($Publish) {
        sha256sum --check SHA256SUMS
        if ($LASTEXITCODE -ne 0) { throw 'Release checksum verification failed.' }
        & "$PSScriptRoot/check-release-target.ps1" -Version $Version
        gh release create $tag @files SHA256SUMS --repo $env:GITHUB_REPOSITORY --verify-tag --latest --title "GameReader $Version" --notes-file notes.md
        if ($LASTEXITCODE -ne 0) { throw 'Publication failed. Check GitHub for a partial draft before retrying.' }
    }
} finally {
    Pop-Location
}
