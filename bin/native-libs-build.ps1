# Builds MNN and libopus from source with the exact
# flags in their build.rs files, and packs the results for
# `bin/native-libs-fetch.ps1` / the `GR_*_PREFIX` build.rs overrides.
#
# The libs are harvested from a real `cargo build`, via the `out_dir` of each
# build script — the CMake flags are not repeated here, so the prebuilt libs
# cannot drift from build.rs.
#
#   ./bin/native-libs-build.ps1 [-Triple x86_64-pc-windows-msvc] [-Out dist/native-libs]
#
# Output: <Out>/native-libs-<id>-<triple>.zip (+ .sha256) containing
#   opus/lib/opus.lib   mnn/lib/MNN.lib + mnn/include/**

param(
    [string]$Triple = 'x86_64-pc-windows-msvc',
    [string]$Out = 'dist/native-libs'
)

$ErrorActionPreference = 'Stop'
Set-Location (Resolve-Path "$PSScriptRoot/..")

$id = & "$PSScriptRoot/native-libs-id.ps1"

# The point is to build from source — an inherited prefix would link a stale lib.
foreach ($name in 'GR_MNN_PREFIX', 'GR_OPUS_PREFIX') {
    Remove-Item "Env:$name" -ErrorAction SilentlyContinue
}

Write-Host "native libs $id for $Triple"
$outDirs = @{}
cargo build --release --target $Triple -p gr-opus -p gr-ocr-mnn `
    --message-format=json-render-diagnostics | ForEach-Object {
    if ($_ -notmatch '^\{') { return }
    $message = $_ | ConvertFrom-Json
    if ($message.reason -ne 'build-script-executed') { return }
    foreach ($crate in 'gr-opus', 'gr-ocr-mnn') {
        # package_id is `path+file:///…/<crate>#<ver>` (or `<crate>@<ver>` /
        # `<crate> <ver> (…)` on other cargo versions).
        if ($message.package_id -match "$crate[#@ ]") { $outDirs[$crate] = $message.out_dir }
    }
}
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
foreach ($crate in 'gr-opus', 'gr-ocr-mnn') {
    if (-not $outDirs[$crate]) { throw "no build-script output seen for $crate" }
}

$stage = Join-Path $Out "stage-$Triple"
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$stage/opus/lib", "$stage/mnn/lib" | Out-Null

function Copy-Required($crate, $relative, $destination) {
    $source = Join-Path $outDirs[$crate] $relative
    if (-not (Test-Path $source)) { throw "$crate produced no $relative (looked in $($outDirs[$crate]))" }
    Copy-Item $source $destination -Recurse
}
Copy-Required 'gr-opus' 'lib/opus.lib' "$stage/opus/lib/"
Copy-Required 'gr-ocr-mnn' 'lib/MNN.lib' "$stage/mnn/lib/"
Copy-Required 'gr-ocr-mnn' 'include' "$stage/mnn/"

$zip = Join-Path $Out "native-libs-$id-$Triple.zip"
Remove-Item $zip -ErrorAction SilentlyContinue
Compress-Archive -Path "$stage/*" -DestinationPath $zip
Remove-Item $stage -Recurse -Force

$sha = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$sha  $(Split-Path $zip -Leaf)" | Set-Content "$zip.sha256" -NoNewline
Write-Host "wrote $zip ($sha)"
