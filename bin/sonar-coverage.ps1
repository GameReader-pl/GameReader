[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $InputLcov,
    [Parameter(Mandatory)] [string] $OutputLcov,
    [string] $OutputGeneric
)
$ErrorActionPreference = 'Stop'
$projectRoot = [IO.Path]::GetFullPath((Split-Path $PSScriptRoot -Parent)).Replace('\', '/').TrimEnd('/')
$InputLcov = [IO.Path]::GetFullPath($InputLcov, (Get-Location).Path)
$OutputLcov = [IO.Path]::GetFullPath($OutputLcov, (Get-Location).Path)
if ($OutputGeneric) { $OutputGeneric = [IO.Path]::GetFullPath($OutputGeneric, (Get-Location).Path) }
$normalized = [Collections.Generic.List[string]]::new()
$files = @{}
$currentFile = $null
foreach ($record in [IO.File]::ReadAllLines($InputLcov)) {
    if ($record.StartsWith('SF:')) {
        $path = $record.Substring(3).Replace('\', '/')
        if ($path.StartsWith("$projectRoot/", [StringComparison]::OrdinalIgnoreCase)) {
            $path = $path.Substring($projectRoot.Length + 1)
        }
        if ($path -notmatch '^(src|crates)/') { $currentFile = $null; continue }
        $currentFile = $path
        $normalized.Add("SF:$path")
        if (-not $files.ContainsKey($path)) { $files[$path] = @{ Lines = @{}; Branches = @{} } }
        continue
    }
    if (-not $currentFile) { continue }
    $normalized.Add($record)
    if ($record.StartsWith('DA:')) {
        $values = $record.Substring(3).Split(',')
        $line = [int] $values[0]
        $files[$currentFile].Lines[$line] += [long] $values[1]
    } elseif ($record.StartsWith('BRDA:')) {
        $values = $record.Substring(5).Split(',')
        $line = [int] $values[0]
        if (-not $files[$currentFile].Branches.ContainsKey($line)) {
            $files[$currentFile].Branches[$line] = @{ Total = 0; Covered = 0 }
        }
        $files[$currentFile].Branches[$line].Total++
        if ($values[3] -ne '-' -and [long] $values[3] -gt 0) {
            $files[$currentFile].Branches[$line].Covered++
        }
    } elseif ($record -eq 'end_of_record') { $currentFile = $null }
}
if ($files.Count -eq 0) { throw "No application source coverage found in $InputLcov." }
[IO.File]::WriteAllLines($OutputLcov, $normalized, [Text.UTF8Encoding]::new($false))
if ($OutputGeneric) {
    $settings = [Xml.XmlWriterSettings]::new()
    $settings.Indent = $true
    $settings.Encoding = [Text.UTF8Encoding]::new($false)
    $writer = [Xml.XmlWriter]::Create($OutputGeneric, $settings)
    try {
        $writer.WriteStartDocument()
        $writer.WriteStartElement('coverage')
        $writer.WriteAttributeString('version', '1')
        foreach ($path in ($files.Keys | Sort-Object)) {
            if ($files[$path].Lines.Count -eq 0) { continue }
            # Generic coverage requires branches to belong to a line-hit entry.
            # Preserve LCOV branch-only points on the nearest measured line.
            foreach ($branchLine in @($files[$path].Branches.Keys)) {
                if ($files[$path].Lines.ContainsKey($branchLine)) { continue }
                $nearestLine = $files[$path].Lines.Keys | Sort-Object { [Math]::Abs($_ - $branchLine) }, { $_ } | Select-Object -First 1
                if (-not $files[$path].Branches.ContainsKey($nearestLine)) {
                    $files[$path].Branches[$nearestLine] = @{ Total = 0; Covered = 0 }
                }
                $files[$path].Branches[$nearestLine].Total += $files[$path].Branches[$branchLine].Total
                $files[$path].Branches[$nearestLine].Covered += $files[$path].Branches[$branchLine].Covered
                $files[$path].Branches.Remove($branchLine)
            }
            $writer.WriteStartElement('file')
            $writer.WriteAttributeString('path', $path)
            foreach ($line in ($files[$path].Lines.Keys | Sort-Object)) {
                $writer.WriteStartElement('lineToCover')
                $writer.WriteAttributeString('lineNumber', [string] $line)
                $writer.WriteAttributeString('covered', ([bool] ($files[$path].Lines[$line] -gt 0)).ToString().ToLowerInvariant())
                if ($files[$path].Branches.ContainsKey($line)) {
                    $writer.WriteAttributeString('branchesToCover', [string] $files[$path].Branches[$line].Total)
                    $writer.WriteAttributeString('coveredBranches', [string] $files[$path].Branches[$line].Covered)
                }
                $writer.WriteEndElement()
            }
            $writer.WriteEndElement()
        }
        $writer.WriteEndElement()
        $writer.WriteEndDocument()
    } finally { $writer.Dispose() }
}
Write-Output "Coverage normalized for $($files.Count) source files."


