#Requires -Version 7
<#
.SYNOPSIS
  Writes latest.json, the file installed apps read to find an update.

.DESCRIPTION
  Lists only the NSIS installer. A plain `windows-x86_64` entry would also be
  offered to MSI installations, which must not run the NSIS installer.

.PARAMETER Installer
  The NSIS setup file. Its signature is read from `<Installer>.sig`.
.PARAMETER Version
  Released version, without a leading `v`.
.PARAMETER DownloadUrl
  Public URL the installer will have once the release is published.
.PARAMETER Notes
  Plain-text release notes shown in the app.
#>
param(
    [Parameter(Mandatory)] [string] $Installer,
    [Parameter(Mandatory)] [string] $Version,
    [Parameter(Mandatory)] [string] $DownloadUrl,
    [string] $Notes = ''
)

$ErrorActionPreference = 'Stop'

$signaturePath = "$Installer.sig"
if (-not (Test-Path $signaturePath)) {
    throw "No signature at $signaturePath. Bundle with tauri.release.conf.json and the signing key set."
}

[ordered]@{
    version   = $Version
    notes     = $Notes
    pub_date  = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = [ordered]@{
        'windows-x86_64-nsis' = [ordered]@{
            signature = (Get-Content $signaturePath -Raw).Trim()
            url       = $DownloadUrl
        }
    }
} | ConvertTo-Json -Depth 5 | Set-Content latest.json -Encoding utf8NoBOM
