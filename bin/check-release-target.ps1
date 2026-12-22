#Requires -Version 7
# Run before the build and again just before publication. A moved tag or
# a newer release during the build must not change what players receive.
param([Parameter(Mandatory)] [version] $Version)

$ErrorActionPreference = 'Stop'
$tag = "v$Version"
$commit = git rev-parse HEAD
if ($LASTEXITCODE -ne 0) { throw 'Cannot identify the checked-out commit.' }
$remote = gh api "repos/$env:GITHUB_REPOSITORY/commits/refs/tags/$tag" --jq .sha
if ($LASTEXITCODE -ne 0 -or $commit -cne $remote) { throw "$tag no longer points to $commit." }

$releases = gh api --paginate "repos/$env:GITHUB_REPOSITORY/releases?per_page=100" --jq '.[] | [.tag_name, .draft, .prerelease] | @tsv'
if ($LASTEXITCODE -ne 0) { throw 'Cannot list releases.' }
foreach ($release in $releases) {
    $name, $draft, $preview = $release -split '\t'
    if ($name -eq $tag) { throw "A release or draft for $tag already exists." }
    if ($draft -eq 'true' -or $preview -eq 'true') { continue }
    if ($name -cmatch '^v([0-9]+\.[0-9]+\.[0-9]+)$' -and [version]$Matches[1] -ge $Version) {
        throw "$name is already published. Choose a higher version."
    }
}
