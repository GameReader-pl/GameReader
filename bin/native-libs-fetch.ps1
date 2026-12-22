# Downloads the prebuilt native libs (MNN, libopus) that
# match the current submodule pointers and build.rs files, and points the
# GR_MNN_PREFIX / GR_OPUS_PREFIX overrides at them so cargo
# skips compiling them. Fails — it does not fall back to a source build — when
# no prebuilt exists for the current id, so a bumped submodule can never link a
# stale lib. Publishing is `bin/native-libs-build.ps1`; no GitHub workflow
# publishes these assets, so this is a local/manual optimization.
#
#   ./bin/native-libs-fetch.ps1 [-Triple x86_64-pc-windows-msvc]
#
# In GitHub Actions the variables are appended to $GITHUB_ENV for later steps;
# locally they are printed as PowerShell assignments to paste or dot-source.
# Needs the `gh` CLI, authenticated (GH_TOKEN in CI).

param(
    [string]$Triple = 'x86_64-pc-windows-msvc'
)

$ErrorActionPreference = 'Stop'
Set-Location (Resolve-Path "$PSScriptRoot/..")

$id = & "$PSScriptRoot/native-libs-id.ps1"
$tag = "native-libs-$id"
$asset = "native-libs-$id-$Triple.zip"
$root = Join-Path (Get-Location) "target/native-libs/$id/$Triple"

if (-not (Test-Path "$root/mnn/lib/MNN.lib")) {
    $download = Join-Path ([System.IO.Path]::GetTempPath()) "gr-native-libs-$id-$Triple"
    Remove-Item $download -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory $download | Out-Null

    gh release download $tag --pattern "$asset*" --dir $download
    if ($LASTEXITCODE -ne 0) {
        throw "no prebuilt native libs for $tag ($Triple). Publish them first with bin/native-libs-build.ps1; no GitHub workflow builds these assets."
    }

    $expected = (Get-Content "$download/$asset.sha256" -Raw).Split(' ')[0].Trim()
    $actual = (Get-FileHash "$download/$asset" -Algorithm SHA256).Hash.ToLower()
    if ($expected -ne $actual) { throw "checksum mismatch for ${asset}: expected $expected, got $actual" }

    Remove-Item $root -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $root | Out-Null
    Expand-Archive "$download/$asset" -DestinationPath $root
    Remove-Item $download -Recurse -Force
}

$variables = [ordered]@{
    GR_MNN_PREFIX  = "$root/mnn"
    GR_OPUS_PREFIX = "$root/opus"
}
foreach ($entry in $variables.GetEnumerator()) {
    if ($env:GITHUB_ENV) {
        "$($entry.Key)=$($entry.Value)" | Out-File -FilePath $env:GITHUB_ENV -Append -Encoding utf8
    } else {
        Write-Output "`$env:$($entry.Key) = '$($entry.Value)'"
    }
}
Write-Host "native libs $id ready in $root"
