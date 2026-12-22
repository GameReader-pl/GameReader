#Requires -Version 7.4
[CmdletBinding(DefaultParameterSetName = 'Build')]
param(
    [Parameter(ParameterSetName = 'Build')] [string] $FromVersion = '1.0.0',
    [Parameter(ParameterSetName = 'Build')] [string] $ToVersion = '1.0.1',
    [Parameter(ParameterSetName = 'Build')] [ValidateRange(1, 65535)] [int] $Port = 8765,
    [Parameter(ParameterSetName = 'Build')] [switch] $BuildOnly,
    [Parameter(Mandatory, ParameterSetName = 'Serve')] [string] $Serve
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'The NSIS update test requires x64 Windows.'
}

function Start-UpdateFeed([string] $FeedPath) {
    $server = @'
const feed = process.argv[1];
const manifest = Bun.file(feed + "/latest.json");
const update = (await manifest.json()).platforms["windows-x86_64-nsis"];
const url = new URL(update.url);
const name = decodeURIComponent(url.pathname.slice(1));
if (!/^[\w .-]+\.exe$/.test(name)) throw new Error("Invalid installer filename: " + name);
const installer = Bun.file(feed + "/" + name);
if (!(await installer.exists())) throw new Error("Missing update installer: " + installer.name);

Bun.serve({
  hostname: "127.0.0.1",
  port: Number(url.port || 80),
  fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === "/latest.json") {
      return new Response(manifest, { headers: { "Cache-Control": "no-store" } });
    }
    if (path === url.pathname) return new Response(installer);
    return new Response("Not found", { status: 404 });
  },
});
console.log("Serving http://127.0.0.1:" + (url.port || 80) + "/latest.json (Ctrl+C to stop)");
'@
    bun -e $server -- (Resolve-Path -LiteralPath $FeedPath).Path
}

if ($PSCmdlet.ParameterSetName -eq 'Serve') {
    Start-UpdateFeed (Join-Path $Serve 'feed')
    return
}

foreach ($version in $FromVersion, $ToVersion) {
    if ($version -cnotmatch '\A([1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,4})\z' -or
        [int]$Matches[1] -gt 255 -or [int]$Matches[2] -gt 255 -or [int]$Matches[3] -gt 65535) {
        throw "Expected a stable version within Windows installer limits, got '$version'."
    }
}
if ([version]$FromVersion -ge [version]$ToVersion) {
    throw 'ToVersion must be higher than FromVersion.'
}

$root = (Resolve-Path "$PSScriptRoot/..").Path
$target = 'x86_64-pc-windows-msvc'
$product = 'GameReader Updater Test'
$baseUrl = "http://127.0.0.1:$Port"
$signingVariables = 'TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PATH', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD'
$previousSigningEnvironment = @{}
foreach ($name in $signingVariables) {
    $previousSigningEnvironment[$name] = [Environment]::GetEnvironmentVariable($name)
}

Push-Location $root
try {
    $runs = (New-Item -ItemType Directory -Force -Path 'target/update-test').FullName
    $buildLock = [IO.File]::Open((Join-Path $runs 'build.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
    if (!(Test-Path node_modules/@tauri-apps/cli/tauri.js)) {
        bun install --frozen-lockfile
    }
    $targetDir = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).target_directory
    $bundleDir = Join-Path $targetDir "$target/release/bundle/nsis"
    $run = (New-Item -ItemType Directory -Path (Join-Path $runs ([guid]::NewGuid().ToString('N')))).FullName
    $feed = (New-Item -ItemType Directory -Path (Join-Path $run 'feed')).FullName
    $key = Join-Path $run 'updater.key'
    $override = Join-Path $run 'tauri.local-update.conf.json'

    foreach ($name in $signingVariables) {
        [Environment]::SetEnvironmentVariable($name, $null)
    }
    bun run tauri signer generate --ci -w $key *> $null
    $env:TAURI_SIGNING_PRIVATE_KEY = $key
    $config = @{
        productName = $product
        mainBinaryName = 'GameReaderUpdaterTest'
        identifier = 'pl.gamereader.updatertest'
        plugins = @{
            updater = @{
                pubkey = (Get-Content -LiteralPath "$key.pub" -Raw).Trim()
                endpoints = @("$baseUrl/latest.json")
                dangerousInsecureTransportProtocol = $true
            }
        }
    }

    foreach ($version in $FromVersion, $ToVersion) {
        $config.version = $version
        $config | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $override -Encoding utf8NoBOM
        Write-Host "Building $product $version..."
        bun run tauri build --ci --target $target --bundles nsis --config crates/gr-tauri/tauri.release.conf.json --config $override -- --locked

        $file = "${product}_${version}_x64-setup.exe"
        $installer = Join-Path $bundleDir $file
        $signature = (Get-Content -LiteralPath "$installer.sig" -Raw).Trim()
        $comment = ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($signature)) -split '\r?\n')[2]
        if (($comment -split "`t") -cnotcontains "version:$version") {
            throw "The installer signature does not declare version $version."
        }
        $destination = if ($version -eq $ToVersion) { $feed } else { $run }
        Copy-Item -LiteralPath $installer, "$installer.sig" -Destination $destination
    }

    Push-Location $feed
    try {
        & "$PSScriptRoot/make-update-manifest.ps1" -Installer $file -Version $ToVersion `
            -DownloadUrl "$baseUrl/$([uri]::EscapeDataString($file))" -Notes "Lokalny test aktualizacji do $ToVersion."
    } finally {
        Pop-Location
    }
} finally {
    if ($buildLock) { $buildLock.Dispose() }
    foreach ($name in $signingVariables) {
        [Environment]::SetEnvironmentVariable($name, $previousSigningEnvironment[$name])
    }
    if ($key -and (Test-Path -LiteralPath $key -PathType Leaf)) {
        Remove-Item -LiteralPath $key
    }
    Pop-Location
}

Write-Host "Install first: $(Join-Path $run "${product}_${FromVersion}_x64-setup.exe")"
Write-Host "Update installer: $(Join-Path $feed $file)"
Write-Host "Restart feed: pwsh -File bin/test-nsis-update.ps1 -Serve '$run'"
if (!$BuildOnly) {
    Start-UpdateFeed $feed
}
