[CmdletBinding()]
param(
    # The pull-request `rust-quality.yml` workflow runs only the steps that compile
    # nothing (`-Only fmt,audit,deny`). The compiling steps live in the
    # platform workflows (`.github/workflows/linux-quality.yml`,
    # `.github/workflows/windows-quality.yml`) and stay available
    # locally as one command. The prebuilt MNN/libopus helper
    # (`bin/native-libs-fetch.ps1`) is a local/manual optimization, not part of
    # CI. `bun run quality:rust` defaults to `all`.
    #
    # `test` and `coverage` are deliberately excluded from `all`: `coverage` is
    # an instrumented rebuild of every included crate plus a full test run, and
    # `test` is the same test run uninstrumented — both on top of the
    # clippy/doc compiles `all` already pays for. Run coverage explicitly via
    # `bun run quality:rust:coverage` (`-Only coverage`).
    [ValidateSet('all', 'fmt', 'lint', 'audit', 'deny', 'doc', 'test', 'coverage')]
    [string[]] $Only = @('all')
)

$ErrorActionPreference = "Stop"

# Scoped to the "logic" crates: pure/testable ports, DB/library/session domain
# code, and Tauri command handlers. Excludes crates that only wrap native code,
# DLL injection, or hardware/OS APIs with no meaningful way to exercise them in
# a test run (gr-hook-runtime-*, gr-hook-injector-*, gr-hook-plugins-*,
# gr-os-windows, gr-overlay*, gr-ocr-mnn, gr-ocr-engine) and `xtask`, a
# build-orchestration CLI that shells out to real `cargo build` — dev tooling,
# not shipped backend logic. Shared by the `test` and `coverage` steps.
$LogicPackages = @(
    'gr-core', 'gr-db', 'gr-library', 'gr-session', 'gr-repository', 'gr-tauri',
    'gr-devtools', 'gr-rapidfuzz', 'gr-logging', 'gr-audio', 'gr-opus',
    'gr-hook-ipc', 'gr-hook-abi', 'gr-update'
)

function Test-Step {
    param([Parameter(Mandatory)] [string] $Name)
    # `test` and `coverage` never ride along on `all` — see the param block comment.
    if ($Name -in 'test', 'coverage') { return $Only -contains $Name }
    return ($Only -contains 'all') -or ($Only -contains $Name)
}

$Selected = @('fmt', 'lint', 'audit', 'deny', 'doc', 'test', 'coverage') | Where-Object { Test-Step $_ }
if ($Selected.Count -eq 0) { Write-Error "no steps selected"; exit 1 }
$script:StepIndex = 0
$script:StepTotal = $Selected.Count

function Write-Step {
    param([Parameter(Mandatory)] [string] $Text)
    $script:StepIndex++
    Write-Host "[$script:StepIndex/$script:StepTotal] $Text"
}

if (Test-Step 'fmt') {
    Write-Step "cargo fmt --check"
    cargo fmt --all -- --check
    if ($LASTEXITCODE -ne 0) { Write-Error "rustfmt reported formatting diffs. Run: cargo fmt --all"; exit $LASTEXITCODE }
}

if (Test-Step 'lint') {
    Write-Step "cargo clippy --workspace --all-targets --locked -- -D warnings"
    cargo clippy --workspace --all-targets --locked -- -D warnings
    if ($LASTEXITCODE -ne 0) { Write-Error "clippy reported warnings/errors"; exit $LASTEXITCODE }
}

if (Test-Step 'audit') {
    # `deny.toml`'s `ignore` array is the single source of truth. This list used
    # to be restated here and drifted: RUSTSEC-2023-0089 and RUSTSEC-2025-0141
    # were waived in deny.toml but not for cargo-audit, so the two tools
    # disagreed about what was accepted. Parse it instead of copying it — the
    # per-advisory rationale lives in deny.toml next to each entry.
    $DenyToml = Join-Path $PSScriptRoot ".." | Join-Path -ChildPath "deny.toml"
    $DenyLines = @(Get-Content -LiteralPath $DenyToml)
    $Match = $DenyLines | Select-String -Pattern '^\s*ignore\s*=\s*\[' | Select-Object -First 1
    if (-not $Match) { Write-Error "no 'ignore = [' array found in $DenyToml"; exit 1 }

    # LineNumber is 1-based, so it is already the index of the line *after* the
    # opening bracket in the 0-based array.
    $AuditIgnores = @()
    for ($i = $Match.LineNumber; $i -lt $DenyLines.Count; $i++) {
        if ($DenyLines[$i] -match '^\s*\]') { break }
        if ($DenyLines[$i] -match '(RUSTSEC-\d{4}-\d{4})') { $AuditIgnores += $Matches[1] }
    }
    if ($AuditIgnores.Count -eq 0) { Write-Error "parsed an empty ignore list from $DenyToml"; exit 1 }
    $AuditIgnoreArgs = ($AuditIgnores | ForEach-Object { "--ignore", $_ })

    Write-Step "cargo audit ($($AuditIgnores.Count) advisories waived via deny.toml)"
    cargo audit @AuditIgnoreArgs
    if ($LASTEXITCODE -ne 0) { Write-Error "cargo audit found advisories"; exit $LASTEXITCODE }
}

if (Test-Step 'deny') {
    Write-Step "cargo deny check"
    cargo deny check
    if ($LASTEXITCODE -ne 0) { Write-Error "cargo deny found issues"; exit $LASTEXITCODE }
}

if (Test-Step 'doc') {
    Write-Step "cargo doc --workspace --no-deps --locked"
    $env:RUSTDOCFLAGS = "-D warnings"
    cargo doc --workspace --no-deps --locked
    if ($LASTEXITCODE -ne 0) { Write-Error "rustdoc reported warnings/errors"; exit $LASTEXITCODE }
}

if (Test-Step 'test') {
    $PackageArgs = $LogicPackages | ForEach-Object { '-p', $_ }
    Write-Step "cargo test ($($LogicPackages.Count) crates, --locked)"
    cargo test --locked @PackageArgs
    if ($LASTEXITCODE -ne 0) { Write-Error "a test failed"; exit $LASTEXITCODE }
}

if (Test-Step 'coverage') {
    $PackageArgs = $LogicPackages | ForEach-Object { '-p', $_ }

    # Within those crates, a handful of files are themselves generated code or
    # thin OS/hardware/native-model glue with no meaningful unit-test surface:
    # specta-generated TS bindings, Tauri app bootstrap, system tray, native
    # window handles, process-memory reads, global hotkeys, real audio device
    # playback, overlay window control, OS window/monitor enumeration, and the
    # dev-only live screen-capture / native OCR model singleton preview path.
    # `gr-logging`'s `crash.rs` (panic hook writing to real fs, chains the
    # previous global hook) and `lib.rs` (subscriber/registry init wiring) are
    # the same kind of side-effecting glue. `gr-audio`'s `engine.rs`/
    # `audio_thread.rs` open and drive the real default output device on a
    # dedicated OS thread (no fake/null device to test against) — `tempo.rs`
    # and `ducking_policy.rs` already carry the crate's pure decision logic.
    # Mirrors the frontend gate's exclusion of generated bindings in
    # `frontend-quality.yml`.
    $IgnoreRegex = 'gr-tauri[/\\]src[/\\](bindings|lib|main|tray|main_window|mem_diag|shortcuts|sfx|overlay_rois)\.rs' + `
        '|gr-tauri[/\\]src[/\\]commands[/\\](overlay|capture_target|capture_target_thumbnails)\.rs' + `
        '|gr-tauri[/\\]src[/\\]commands[/\\]dev_preview[/\\](capture|engine|ocr_preview|roi_preview)\.rs' + `
        '|gr-logging[/\\]src[/\\](crash|lib)\.rs' + `
        '|gr-audio[/\\]src[/\\](engine|audio_thread)\.rs'

    Write-Step "cargo llvm-cov ($($LogicPackages.Count) crates, fail-under-lines 80)"
    cargo llvm-cov --locked @PackageArgs `
        --ignore-filename-regex $IgnoreRegex `
        --html --output-dir coverage/rust `
        --fail-under-lines 80
    if ($LASTEXITCODE -ne 0) { Write-Error "Rust coverage is below the 80% line threshold, or a test failed. See coverage/rust/html/index.html"; exit $LASTEXITCODE }
}

Write-Host "Rust quality gate passed ($($Selected -join ', '))."
