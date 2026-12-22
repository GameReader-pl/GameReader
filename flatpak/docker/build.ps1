[CmdletBinding()]
param(
  [ValidateSet('thin', 'false')]
  [string]$Lto = 'thin',
  # 0 = let the container pick a value from its available memory and CPU count.
  [ValidateRange(0, 64)]
  [int]$Jobs = 0,
  [string]$Image = 'gamereader-flatpak-builder:local'
)

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$outDir = Join-Path $repoRoot 'target\flatpak'

# Native probes write to stderr on failure. Windows PowerShell 5.1 turns that
# into a terminating error when it is merged into the success stream under
# ErrorActionPreference=Stop, so probe with the preference temporarily relaxed.
$previousPreference = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
& docker version --format '{{.Server.Os}}' 2>$null | Out-Null
$dockerOk = $LASTEXITCODE -eq 0
$dockerOs = ''
if ($dockerOk) {
  $dockerOs = (& docker version --format '{{.Server.Os}}' 2>$null | Out-String).Trim()
}
$ErrorActionPreference = $previousPreference

if (-not $dockerOk) { throw 'Docker Desktop is not running.' }
if ($dockerOs -ne 'linux') {
  throw "Docker must use Linux containers (reported: '$dockerOs')."
}

New-Item -ItemType Directory -Force -Path $outDir | Out-Null

$head = (& git -C $repoRoot rev-parse --short HEAD).Trim()
if ($LASTEXITCODE -ne 0) { throw 'git rev-parse failed.' }

# The bundle is always built from the local working tree: committed files plus
# uncommitted edits and untracked, non-ignored files. Snapshot it as a git tree
# object through a throwaway index, which leaves the real index and HEAD
# untouched while git applies .gitattributes and line-ending normalization.
# The container archives this tree from the read-only checkout, so ignored
# build output (target/, node_modules/, .svelte-kit/) never enters the source.
$tempIndex = Join-Path $outDir 'source-worktree.index'
Remove-Item -Force -ErrorAction SilentlyContinue $tempIndex
$previousIndex = $env:GIT_INDEX_FILE
$env:GIT_INDEX_FILE = $tempIndex
try {
  & git -C $repoRoot read-tree HEAD
  if ($LASTEXITCODE -ne 0) { throw 'git read-tree failed.' }
  # Normalize CRLF to LF. The Flatpak build and the desktop/AppStream
  # validators require LF; binary files are left untouched by git's
  # conversion. safecrlf=false suppresses one warning per converted file
  # (which can also stall the native stderr pipe).
  & git -C $repoRoot -c core.autocrlf=input -c core.safecrlf=false add -A
  if ($LASTEXITCODE -ne 0) { throw 'git add of the working tree failed.' }
  $sourceRef = (& git -C $repoRoot write-tree).Trim()
  if ($LASTEXITCODE -ne 0 -or -not $sourceRef) { throw 'git write-tree failed.' }
} finally {
  $env:GIT_INDEX_FILE = $previousIndex
  Remove-Item -Force -ErrorAction SilentlyContinue $tempIndex
}
Write-Host "Source: working tree on top of $head (tree $sourceRef)"

foreach ($path in @('modules\MNN\CMakeLists.txt', 'modules\libopus\CMakeLists.txt')) {
  if (-not (Test-Path (Join-Path $repoRoot $path))) {
    throw "Missing $path. Run: git submodule update --init --recursive"
  }
}

foreach ($volume in @('gamereader-flatpak-system', 'gamereader-flatpak-work', 'gamereader-flatpak-cargo')) {
  & docker volume create $volume > $null
  if ($LASTEXITCODE -ne 0) { throw "Could not create Docker volume $volume." }
}

# Always build. Docker's layer cache makes this cheap, and it avoids a fragile
# image-existence probe that mixes native stderr into PowerShell's error stream.
& docker build --tag $Image $PSScriptRoot
if ($LASTEXITCODE -ne 0) { throw 'Building the Flatpak builder image failed.' }

$runArgs = @(
  'run', '--rm', '--privileged',
  '-v', "${repoRoot}:/src:ro",
  '-v', 'gamereader-flatpak-system:/var/lib/flatpak',
  '-v', 'gamereader-flatpak-work:/work',
  '-v', 'gamereader-flatpak-cargo:/tmp/gamereader-flatpak-cargo-target',
  '-v', "${outDir}:/out",
  '-e', "GR_CARGO_LTO=$Lto",
  '-e', "GR_SOURCE_REF=$sourceRef"
)
if ($Jobs -gt 0) { $runArgs += @('-e', "GR_CARGO_JOBS=$Jobs") }
$runArgs += $Image

& docker @runArgs
if ($LASTEXITCODE -ne 0) { throw 'The Flatpak build failed.' }

$bundle = Get-ChildItem -Path $outDir -Filter '*.flatpak' |
  Sort-Object LastWriteTime -Descending |
  Select-Object -First 1
if (-not $bundle) { throw 'No .flatpak bundle was produced.' }

Write-Host ''
Write-Host "Bundle: $($bundle.FullName)"
Write-Host "Size:   $([math]::Round($bundle.Length / 1MB, 1)) MB"
Write-Host "SHA256: $((Get-FileHash $bundle.FullName -Algorithm SHA256).Hash.ToLowerInvariant())"
Write-Host "Share the .flatpak, .sha256 and INSTALL.txt from $outDir."
