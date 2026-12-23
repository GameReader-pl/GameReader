#Requires -Version 7
# Check the downloaded Store package, including the version that controls upgrades.
param(
    [Parameter(Mandatory)] [string] $Path,
    [Parameter(Mandatory)] [version] $Version
)

$ErrorActionPreference = 'Stop'
$package = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $Path).Path)
try {
    foreach ($name in 'AppxManifest.xml', 'GameReader.exe', 'AppxBlockMap.xml') {
        if (!$package.GetEntry($name).Length) { throw "Missing or empty MSIX entry: $name" }
    }
    $stream = $package.GetEntry('AppxManifest.xml').Open()
    try {
        $manifest = [xml]::new()
        $manifest.XmlResolver = $null
        $manifest.Load($stream)
    } finally {
        $stream.Dispose()
    }
    $identity = $manifest.Package.Identity
    if ($identity.Name -cne 'GameReader.pl.GameReader' -or $identity.ProcessorArchitecture -cne 'x64' -or
        $identity.Version -cne "$Version.0" -or
        $manifest.Package.Applications.Application.Executable -cne 'GameReader.exe') {
        throw "Expected GameReader x64 MSIX version $Version.0."
    }
} finally {
    $package.Dispose()
}
