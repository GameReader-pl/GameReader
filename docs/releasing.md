# Releasing GameReader

**A new stable tag in [GameReader-pl/GameReader](https://github.com/GameReader-pl/GameReader)
publishes immediately after the checks and both builds pass.**
Merging a branch does not release anything. Push one tag at a time. Select any
reviewed commit already on `main` that contains this workflow, the updater public
key and Polish notes for the chosen version.

## Before the first release

- Keep the original repository private. Review the exported files and scan the
  new checkout before pushing. The import includes every tracked file in the
  selected tree, including documentation, screenshots and test fixtures.
- Review the change from GPL-3.0 to PolyForm Noncommercial with prior contributors.
  Check redistribution permissions for screenshots, game text, recordings, icons
  and models. Check that release packages include the project license, required
  notice and applicable [third-party notices](third-party.md).
- Protect `main` against force pushes and direct changes. Require reviewed PRs and
  passing checks. Restrict creation of `v*` tags to release maintainers and block
  updates and deletions. A tag selects the workflow code too, so checking ancestry
  in that workflow alone cannot protect signing credentials.
- Create a GitHub Actions environment named `Production` restricted to selected **tags**
  matching `v*`. Leave required reviewers off for automatic publication. Enable
  private vulnerability reporting, secret scanning and push protection where
  available. Review who can write to the repository.
- Installed apps must be able to read GitHub releases anonymously. Before the
  first public tag, test a real Windows upgrade with a separate test key and
  smoke-test the Linux bundle. See the testing section below.

## One-time updater setup

1. If no signing key exists yet, generate a password-protected key outside the checkout with
   `bun run tauri signer generate -w "$HOME/gamereader-updater.key"`.
   Keep an offline backup of the key and password. Losing them breaks the update
   path for installed versions.
2. Commit only the contents of the `.pub` file as `plugins.updater.pubkey` in
   `crates/gr-tauri/tauri.windows.conf.json`.
3. Store the private file contents and password in the `Production` environment as
   `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
   [Tauri updater signing](https://v2.tauri.app/plugin/updater/) authenticates
   updates. Windows publisher trust requires separate Authenticode signing.
   Existing repository secrets also work. To restrict them to releases, transfer
   both into the tag-restricted environment and remove the repository copies.

## First public import only

Use PowerShell 7.4 or newer. After merging the release preparation PR, run
these commands from the original checkout. Choose a destination that does
not exist. Use your GitHub noreply address for `git config user.email`.

```powershell
git switch main
git pull --ff-only origin main
pwsh -File bin/new-public-repo.ps1 -Destination ../GameReader-public
```

The script creates a local repository with one parentless commit, the same
tracked tree and submodule revisions, and the GitHub username derived from
the noreply address. It leaves the original branches, tags and remotes alone.
It never pushes. The new checkout's `origin` points to `GameReader-pl/GameReader`.

Inspect the result in the new directory. Expect one commit, no tags, and no
refs on the empty GitHub remote. Stop if the remote already has history.

```powershell
Set-Location ../GameReader-public
git log --all --format=fuller
git tag --list
git ls-remote origin
gitleaks git --redact --log-opts="--all --no-textconv"
pwsh -File bin/check-release.ps1 -Tag v2.1.1
```

Review any scan findings before uploading. Push only the public main branch.
If GitHub blocks branch creation, check the ruleset for the initial creation
of `main`. Never force-push or mirror the original repository.

```powershell
git push -u origin main
```

Verify the single public commit on GitHub. Run **Actions → CI → Run workflow**
on `main` and wait for **PR checks** to pass. This builds all three packages
with a disposable updater key. It cannot verify your production signing secret.
From this same **public checkout**, when ready to publish, run the following separately.

```powershell
git tag -a v2.1.1 -m "GameReader 2.1.1"
git push origin refs/tags/v2.1.1
```

Continue development from the public history. To build locally in the exported
checkout, run `git submodule update --init --recursive` and follow the
[development guide](development.md). Once CI has run successfully, add **PR checks**
from GitHub Actions as the required status check in the `main` ruleset. Configure
this separately in each repository. PRs run the [checks selected by changed paths](development.md#ci).
Stable tags always run both platform suites.

## Publish a version

Release reruns the frontend and Rust checks on the tagged commit. The Windows
and Flatpak builds start only after they pass; the Flatpak uses a clean Cargo
target. Publication
requires successful checks, an installable Flatpak, matching MSIX identity and
version, a valid installer signature and verified checksums.

1. In the PR that prepares the release, move the entries under `## [Niewydane]`
   in [CHANGELOG.md](../CHANGELOG.md) to `## [2.1.1] - YYYY-MM-DD`, with the day
   you will tag. Leave an empty `## [Niewydane]` on top and update the links at
   the bottom. The file follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/):
   use only the groups `Dodane`, `Zmienione`, `Zdezaprobowane`, `Usunięte`,
   `Naprawione` and `Bezpieczeństwo`. Write Polish bullets for players that say
   what changed and any action needed. The updater displays plain text, so avoid
   inline Markdown and links. Keep previous sections intact.
2. Merge and pick the tested commit. Check out that commit locally to run
   `pwsh -File bin/check-release.ps1 -Tag v2.1.1`. The check is read-only.
   The stable version must increase and fit the [MSI version fields](https://learn.microsoft.com/en-us/windows/win32/msi/productversion).
3. Tag exactly the reviewed commit. Replace the sample version and SHA.

   ```powershell
   git fetch origin main --tags
   git tag -a v2.1.1 <reviewed-commit-sha> -m "GameReader 2.1.1"
   git push origin refs/tags/v2.1.1
   ```

4. Watch **Release** in Actions. Check the [latest release](https://github.com/GameReader-pl/GameReader/releases/latest)
   and download `latest.json` anonymously after publication. Submit the MSIX
   separately through Partner Center.

The tag supplies the release version. Both runners use `check-release.ps1 -Stamp`
in disposable checkouts to update Tauri, Cargo, npm and Sonar metadata. The title
bar reads the Tauri version. The Store identity adds a fourth component of zero.
The checked-in development version stays synchronized across files and may lag
behind releases. To reproduce a release locally, use a fresh clone at the tag
and run the same stamp command before building.

## Contents of one release

| Asset | Purpose |
| --- | --- |
| `GameReader_<version>_x64-setup.exe` | Windows installer for players |
| `.exe.sig`, `latest.json` | Verified NSIS update and plain Polish notes |
| `GameReader_<version>_x64-store-unsigned.msix` | Partner Center submission, signed by the Store before distribution |
| `GameReader_<version>_x86_64.flatpak` | Manual Linux installation with OCR |
| `SHA256SUMS` | SHA-256 digests of the five files above |

MSI, development and Flatpak builds have no in-app updater. Keep the manifest
target `windows-x86_64-nsis` and the installer name unchanged. Non-app releases
such as native library caches must use `--latest=false`.

## Recovery

Re-run failed jobs for transient errors on the same tag. If uploading assets
left a draft, inspect and remove only that unpublished draft before retrying.
For code or changelog fixes, merge a new commit and use a higher version.
Never move a published tag. Ship a higher patch version to roll back a bad
change, since installed clients reject downgrades.

## Testing

Run `pwsh -File bin/test-release.ps1` after installing the frontend dependencies
and Minisign. It stages sample assets, signs a fixture with a disposable key and
checks the version, release notes, signature and updater manifest without publishing.

- **Standalone (Windows x64):** from a checkout ready to build the Windows app,
  run `pwsh -File bin/test-nsis-update.ps1` with PowerShell 7.4 or later.
  The script generates a disposable key, builds signed NSIS installers for
  `1.0.0` and `1.0.1`, writes
  `latest.json`, and starts a loopback-only server on port 8765. The test
  installers use a separate app identity and data directory for **GameReader
  Updater Test**. If that test app is already installed, uninstall it before
  starting a fresh run.
  1. Leave the server running and install the older setup EXE printed as
     `Install first`.
  2. Open the installed test app and choose **Aktualizacja → Sprawdź → Pobierz →
     Zainstaluj i uruchom ponownie**. Approve the Windows installation prompt.
  3. Reopen the test app if needed. Verify that it shows the newer version and
     that **Sprawdź** reports **Masz najnowszą wersję**.

  Use `-FromVersion`, `-ToVersion` or `-Port` to override the defaults. Use
  `-BuildOnly` to stage the files for a separate server run. To start or
  restart the server, run `pwsh -File bin/test-nsis-update.ps1 -Serve <run-directory>`
  with the printed directory under `target/update-test/`. For a VM test, copy
  that directory and the script to the VM, then run `-Serve` there with PowerShell
  and Bun.
- **Store:** a sideloaded package gets no Store updates. Test with two versions in a Partner
  Center package flight.
