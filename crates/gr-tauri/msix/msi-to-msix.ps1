#Requires -Version 7
<#
.SYNOPSIS
  Convert the Tauri MSI installer output into an unsigned MSIX for Microsoft Store.

.DESCRIPTION
  Partner Center can sign the MSIX automatically with a Store-managed certificate,
  so this script produces an *unsigned* MSIX that you upload as a new package version.

  Run after:
    bun run tauri build --no-bundle
    bun run tauri bundle --config crates/gr-tauri/tauri.microsoftstore.conf.json

  The script expects a single Tauri MSI file in target/release/bundle/msi/ (or the
  per-target folder). It extracts the MSI with msiexec, copies the payload into a
  staging tree, injects an AppxManifest.xml, and repacks with makeappx.exe.

.PARAMETER MsiPath
  Path to the Tauri MSI file. If omitted, the script picks the first .msi under
  target/release/bundle/msi/.

.PARAMETER StagingRoot
  Folder used for MSIX staging. Defaults to target/msix-staging/.

.PARAMETER OutMsix
  Output MSIX path. Defaults to target/release/bundle/msi/GameReader.msix.

.PARAMETER MakeAppxPath
  Path to makeappx.exe. If omitted, the script tries the Windows SDK location.
#>
param(
    [string]$MsiPath = "",
    [string]$StagingRoot = "target/msix-staging",
    [string]$OutMsix = "",
    [string]$MakeAppxPath = ""
)

$ErrorActionPreference = "Stop"

function Resolve-MsiPath {
    if ($MsiPath -and (Test-Path $MsiPath)) { return Resolve-Path $MsiPath }

    $candidates = @(
        "target/release/bundle/msi/*.msi"
        "target/x86_64-pc-windows-msvc/release/bundle/msi/*.msi"
    )
    foreach ($pattern in $candidates) {
        $found = Get-ChildItem -Path $pattern | Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    throw "No MSI file found. Build with: bun run tauri build --no-bundle; bun run tauri bundle --config crates/gr-tauri/tauri.microsoftstore.conf.json"
}

function Resolve-MakeAppx {
    if ($MakeAppxPath -and (Test-Path $MakeAppxPath)) { return $MakeAppxPath }

    $sdkRoots = @(
        "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
        "${env:ProgramFiles}\Windows Kits\10\bin"
        "${env:ProgramFiles(x86)}\Windows Kits\11\bin"
    )
    foreach ($root in $sdkRoots) {
        if (-not (Test-Path $root)) { continue }
        $exe = Get-ChildItem -Path "$root\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending | Select-Object -First 1
        if ($exe) { return $exe.FullName }
    }
    throw "makeappx.exe not found. Install Windows SDK or provide -MakeAppxPath."
}

$msi = Resolve-MsiPath
if (-not $OutMsix) {
    $msiDir = Split-Path $msi -Parent
    $OutMsix = Join-Path $msiDir "GameReader.msix"
}

# An administrative installation requires an absolute target. Preserve its
# directory tree and keep the installer itself outside the package payload.
$work = New-Item -ItemType Directory -Path (Join-Path $StagingRoot ([guid]::NewGuid().ToString()))
$extracted = New-Item -ItemType Directory -Path (Join-Path $work 'extracted')
$staging = New-Item -ItemType Directory -Path (Join-Path $work 'package')
$manifest = Join-Path $staging 'AppxManifest.xml'
$assets = Join-Path $staging 'Assets'

$process = Start-Process -FilePath msiexec.exe -WindowStyle Hidden -Wait -PassThru -ArgumentList @(
    '/a', ('"{0}"' -f $msi), '/qn', ('TARGETDIR="{0}"' -f $extracted.FullName)
)
if ($process.ExitCode -ne 0) { throw "msiexec extraction failed with exit code $($process.ExitCode)" }
$apps = @(Get-ChildItem -LiteralPath $extracted.FullName -Recurse -File -Filter GameReader.exe)
if ($apps.Count -ne 1) { throw "Expected one GameReader.exe, found $($apps.Count)." }
Get-ChildItem -LiteralPath $apps[0].DirectoryName | Where-Object Extension -ne '.msi' | Copy-Item -Destination $staging.FullName -Recurse
foreach ($resource in @(
    'GameReader.exe', 'ocr-models/det.mnn', 'ocr-models/rec.mnn', 'ocr-models/keys.txt',
    'hook/runtime/gr_hook_runtime_x64.dll', 'hook/runtime/gr_hook_runtime_x86.dll',
    'hook/injectors/gr_hook_injector_x64.exe', 'hook/injectors/gr_hook_injector_x86.exe',
    'licenses/GameReader/LICENSE', 'licenses/rapidfuzz/LICENSE-MIT',
    'licenses/libopus/COPYING', 'licenses/MNN/LICENSE.txt'
)) {
    if (!(Test-Path -LiteralPath (Join-Path $staging $resource))) { throw "Missing MSIX payload: $resource" }
}

# The Windows runner has System.Drawing even without ImageMagick.
New-Item -ItemType Directory -Path $assets -Force | Out-Null
Add-Type -AssemblyName System.Drawing
$logo = [Drawing.Image]::FromFile((Resolve-Path 'resources/png/logo2.png').Path)
try {
    foreach ($size in 44, 150) {
        $bitmap = [Drawing.Bitmap]::new($logo, $size, $size)
        try {
            $out = Join-Path $assets "Square$($size)x$($size)Logo.png"
            $bitmap.Save($out, [Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $bitmap.Dispose()
        }
    }
} finally {
    $logo.Dispose()
}

# AppxManifest.xml
# The Store offers an update only for a higher version, and reserves the fourth
# part for itself: it has to be 0.
$appVersion = (Get-Content "$PSScriptRoot/../tauri.conf.json" -Raw | ConvertFrom-Json).version
$version = "$appVersion.0"
$manifestXml = @"
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
         xmlns:mp="http://schemas.microsoft.com/appx/2014/phone/manifest"
         xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
         xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
         IgnorableNamespaces="uap mp rescap">
  <Identity Name="pl.gamereader"
            Publisher="CN=E84C5F0E-170E-4F6D-9975-959C44724B64"
            Version="$version"
            ProcessorArchitecture="x64" />
  <mp:PhoneIdentity PhoneProductId="E84C5F0E-170E-4F6D-9975-959C44724B64" PhonePublisherId="00000000-0000-0000-0000-000000000000" />
  <Properties>
    <DisplayName>GameReader.pl</DisplayName>
    <PublisherDisplayName>CN=E84C5F0E-170E-4F6D-9975-959C44724B64</PublisherDisplayName>
    <Logo>Assets\Square150x150Logo.png</Logo>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.18362.0" MaxVersionTested="10.0.22631.0" />
  </Dependencies>
  <Resources>
    <Resource Language="en-US" />
    <Resource Language="pl-PL" />
  </Resources>
  <Applications>
    <Application Id="GameReader" Executable="GameReader.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="GameReader.pl"
                          Description="GameReader desktop client"
                          BackgroundColor="transparent"
                          Square150x150Logo="Assets\Square150x150Logo.png"
                          Square44x44Logo="Assets\Square44x44Logo.png" />
    </Application>
  </Applications>
  <Capabilities>
    <rescap:Capability Name="runFullTrust" />
  </Capabilities>
</Package>
"@

Set-Content -Path $manifest -Value $manifestXml -Encoding UTF8 -NoNewline

# Pack MSIX
$makeappx = Resolve-MakeAppx
& $makeappx pack /d "$staging" /p "$OutMsix" /o | Out-Host
if ($LASTEXITCODE -ne 0) { throw "makeappx failed" }

Write-Host "MSIX created: $OutMsix"
Write-Host "Upload this file to Partner Center (Store-managed signing)."
