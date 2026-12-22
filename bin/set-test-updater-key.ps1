#Requires -Version 7
# Use only in disposable CI checkouts, before building or verifying the test installer.
param([Parameter(Mandatory)] [string] $PublicKey)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_EVENT_NAME -notin 'pull_request', 'workflow_dispatch') {
    throw 'Test updater keys are restricted to CI rehearsals.'
}
$path = "$PSScriptRoot/../crates/gr-tauri/tauri.windows.conf.json"
$config = Get-Content -Raw -LiteralPath $path | ConvertFrom-Json
$config.plugins.updater.pubkey = (Get-Content -Raw -LiteralPath $PublicKey).Trim()
$config | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $path -Encoding utf8NoBOM
