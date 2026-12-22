#Requires -Version 7
# GitHub renders the original Markdown. The in-app updater shows plain text.
param(
    [Parameter(Mandatory)] [string] $Version,
    [switch] $Markdown
)

$ErrorActionPreference = 'Stop'
$number = [regex]::Escape($Version)
$heading = "^##[ \t]+(?:$number|\[$number\])(?:[ \t]+-[ \t]+[0-9]{4}-[0-9]{2}-[0-9]{2})?\s*$"
$found = $false
$inEntry = $false
$entry = foreach ($line in Get-Content "$PSScriptRoot/../CHANGELOG.md" -Encoding utf8) {
    if ($line -match '^##\s') {
        $inEntry = $line -match $heading
        if ($inEntry) {
            if ($found) { throw "Duplicate CHANGELOG.md entry for $Version." }
            $found = $true
        }
    } elseif ($inEntry -and $line -notmatch '^\[[^\]]+\]:\s') {
        if ($Markdown) { $line } else { $line -replace '^#{3,}\s+', '' }
    }
}
$notes = ($entry -join "`n").Trim()
if ($notes -notmatch '(?m)^- [^\s]') {
    throw "Add a '## $Version' section to CHANGELOG.md with at least one Polish bullet for players."
}
Write-Output $notes
