# Prints the content id of the prebuilt native libs (MNN, libopus).
#
# The id hashes everything that decides what those libs contain: the two
# submodule pointers, the two build.rs files (CMake flags live there) and the
# packaging scripts. Bump a submodule or touch a flag and the id changes, so a
# stale prebuilt can never be fetched for new sources.
#
# `git hash-object` normalizes line endings the same way a commit does, so the
# id is identical on CRLF Windows checkouts and LF runners.

$ErrorActionPreference = 'Stop'
Set-Location (Resolve-Path "$PSScriptRoot/..")

$parts = @()
foreach ($module in 'MNN', 'libopus') {
    $sha = git rev-parse "HEAD:modules/$module"
    if ($LASTEXITCODE -ne 0) { throw "cannot resolve submodule pointer modules/$module" }
    $parts += "modules/${module}:$sha"
}
foreach ($file in @(
        'crates/gr-ocr-mnn/build.rs',
        'crates/gr-opus/build.rs',
        'bin/native-libs-build.ps1',
        'bin/native-libs-id.ps1')) {
    $sha = git hash-object $file
    if ($LASTEXITCODE -ne 0) { throw "cannot hash $file" }
    $parts += "${file}:$sha"
}

$bytes = [System.Text.Encoding]::UTF8.GetBytes(($parts -join "`n"))
$hash = [System.Security.Cryptography.SHA256]::HashData($bytes)
(-join ($hash | ForEach-Object { $_.ToString('x2') })).Substring(0, 16)
