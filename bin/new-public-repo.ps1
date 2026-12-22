#Requires -Version 7.4
<#
.SYNOPSIS
  Prepare the first public checkout from the merged main tree. Never pushes.
.DESCRIPTION
  Run from a clean, up-to-date main checkout. The destination must be new.
  The root commit has no parents and preserves tracked modes and submodule pins.
  Only the new repository gets the public origin. See docs/releasing.md.
#>
param(
    [Parameter(Mandatory)] [string] $Destination
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$source = (Resolve-Path "$PSScriptRoot/..").Path
$target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if (Test-Path -LiteralPath $target) { throw 'Choose a new directory for the public checkout.' }
if ($env:GIT_DIR -or $env:GIT_WORK_TREE -or $env:GIT_INDEX_FILE -or $env:GIT_OBJECT_DIRECTORY -or
    $env:GIT_ALTERNATE_OBJECT_DIRECTORIES) {
    throw 'Run this in a regular shell without Git directory or index overrides.'
}
if ((git -C $source branch --show-current) -cne 'main') { throw 'Switch to the merged main branch first.' }
if (git -C $source status --porcelain --untracked-files=normal --ignore-submodules=untracked) {
    throw 'The source checkout must be clean. Only committed files can be exported.'
}
$heading = Select-String -Path "$source/CHANGELOG.md" -Pattern '^## \[([0-9]+\.[0-9]+\.[0-9]+)\]' | Select-Object -First 1
if (!$heading) { throw 'No release version in CHANGELOG.md.' }
$version = & "$PSScriptRoot/check-release.ps1" -Tag "v$($heading.Matches[0].Groups[1].Value)"
$tree = git -C $source rev-parse 'HEAD^{tree}'
$sensitive = git -C $source ls-tree -r --name-only $tree |
    Where-Object { $_ -match '\.(key|pfx|p12|pem)$|(^|/)\.env($|\.(?!example$))' }
if ($sensitive) { throw "Review sensitive files before exporting: $($sensitive -join ', ')" }
$email = git -C $source config user.email
if ($email -notmatch '^(?:[0-9]+\+)?([a-z0-9-]+)@users\.noreply\.github\.com$') {
    throw 'Set your GitHub noreply address in git config user.email before exporting.'
}
$login = $Matches[1]
foreach ($role in 'GIT_AUTHOR_IDENT', 'GIT_COMMITTER_IDENT') {
    $identity = git -C $source -c "user.name=$login" var $role
    if (!$identity.StartsWith("$login <$email> ")) { throw "Remove the $role identity override." }
}

# Deliberately omit -p. No source branch or tag is created or copied.
$initial = git -C $source -c "user.name=$login" commit-tree $tree -m "First public release of GameReader $version"
git init --quiet --initial-branch=main $target
git -C $target fetch --quiet --no-tags --no-recurse-submodules $source $initial
git -C $target switch --quiet -c main FETCH_HEAD
git -C $target config user.name $login
git -C $target config user.email $email
git -C $target remote add origin https://github.com/GameReader-pl/GameReader.git

$commits = @(git -C $target cat-file --batch-all-objects '--batch-check=%(objecttype)' |
    Where-Object { $_ -eq 'commit' })
if ($commits.Count -ne 1 -or (git -C $target rev-parse HEAD) -cne $initial -or
    (git -C $target rev-parse 'HEAD^{tree}') -cne $tree -or (git -C $target tag --list) -or
    (git -C $target status --porcelain)) {
    throw 'The public checkout failed verification. Do not push this directory.'
}
git -C $target fsck --full --no-progress
git -C $target log -1 --format=fuller
Write-Host "Verified a single root commit for GameReader $version in $target. Nothing was pushed."
