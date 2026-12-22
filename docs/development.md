# Development guide

This guide covers Windows. For Linux see [linux.md](linux.md), and for publishing releases
see [releasing.md](releasing.md).

## Prerequisites

- **Rust** through [rustup](https://rustup.rs). `rust-toolchain.toml` selects the version,
  components and both targets (`x86_64-pc-windows-msvc` and `i686-pc-windows-msvc`); the
  32-bit target is needed to hook 32-bit games. rustup installs them on first use.
- **Visual Studio Build Tools** with the C++ workload.
- **CMake** — builds libopus and MNN.
- **WebView2 Runtime** — runs the app window. Windows 11 and most Windows 10 machines
  already have it.
- **LLVM** — `bindgen` needs `libclang`. If the build cannot find it, set `LIBCLANG_PATH`
  to the LLVM `bin` directory.
- **[Bun](https://bun.sh)** — frontend package manager and script runner.
- **cargo-audit** and **cargo-deny** — only for the Rust quality gate. Install both with
  `pwsh bin/install-rust-tools.ps1`.

## Getting the source

Native libraries are git submodules, so clone recursively:

```sh
git clone --recurse-submodules https://github.com/GameReader-pl/GameReader.git
cd GameReader

# already cloned without --recurse-submodules?
git submodule update --init --recursive
```

## Running

```sh
bun install
bun run hook:build
bun run tauri dev
```

`hook:build` stages the hook runtime and injectors in `target/hook-resources/hook/`.
The Windows build configuration requires that folder, so run it before the first build and
again after you change the hook crates.

The first build compiles MNN from source, which takes several minutes; later builds are
cached. `bun run tauri dev` starts the Vite server and the Rust backend together. The
frontend runs in a native webview — opening the Vite port in a browser does not give you a
working app.

## Building installers

```sh
bun run tauri build
```

This produces an NSIS installer in `target/release/bundle/nsis/` and an MSI in
`target/release/bundle/msi/`. The build also rebuilds the hook runtime and injectors in
release mode. The app installs for all users into `C:\Program Files\GameReader` by default.

For the Microsoft Store the MSI is repackaged as MSIX; see
[`crates/gr-tauri/AGENTS.md`](../crates/gr-tauri/AGENTS.md).

Game hook plugins are not part of the installer. They ship inside voice packs or come from
a repository; build them with `bun run hook:build-plugins`.

## Common commands

| Command | What it does |
| --- | --- |
| `bun run tauri dev` | Run the app with hot reload |
| `bun run bindings` | Regenerate `src/lib/bindings.ts` after changing a Tauri command |
| `bun run check` | `svelte-check` over the frontend |
| `bun run test` | Frontend tests (Vitest) |
| `bun run test:coverage` | Frontend tests with the 80% coverage gate |
| `bun run quality:ui` | Prettier check, ESLint, svelte-check and coverage |
| `bun run quality:rust` | fmt, clippy, audit, deny and rustdoc |
| `cargo test --workspace` | Rust tests on supported targets. On Windows, use the split commands below. |
| `bun run hook:build` | Build and stage the hook runtime and injectors |
| `bun run hook:build-plugins` | Build the game hook plugins |
| `bun run kpi:ocr` | OCR regression gate: accuracy, latency and memory on four games from `tweaks/` |

To run only some of the Rust checks:

```sh
pwsh bin/rust-quality-gate.ps1 -Only fmt,audit,deny   # compiles nothing
pwsh bin/rust-quality-gate.ps1 -Only lint             # clippy only
```

## Repository layout

```
crates/          Rust workspace (see AGENTS.md for the full crate map)
  gr-core          domain types, traits, session ports — no I/O
  gr-db            SQLite persistence for settings and pack metadata
  gr-library       voice pack import and ZIP loading
  gr-repository    HTTPS catalog fetching and pack downloads
  gr-session       connects a subtitle provider to the audio engine
  gr-audio         rodio playback and pitch-preserving time-stretch
  gr-opus          Ogg/Opus encode and decode over libopus
  gr-ocr           OCR subtitle provider
  gr-ocr-engine    text detection and recognition over PP-OCR models
  gr-ocr-mnn       MNN bindings (CPU only)
  gr-hook*         game hooks: ABI, IPC, runtime, injector, plugins
  gr-os            platform facade
  gr-os-windows    Windows capture and audio ducking
  gr-os-linux      Linux portal ScreenCast and PipeWire capture
  gr-overlay*      on-screen overlay
  gr-update        app self-update
  gr-devtools      voice pack authoring, validation and build
  gr-logging       tracing, per-session logs, crash reports
  gr-rapidfuzz     pure-Rust port of rapidfuzz-cpp matching
  gr-tauri         composition root: Tauri commands and events
  xtask            build orchestration for the hook runtime and plugins
src/             SvelteKit frontend
tests/           frontend tests (Vitest)
modules/         upstream C/C++ sources as git submodules
resources/       OCR models, sounds, icons, legal notice
docs/            guides and repository index JSON schemas
bin/             helper scripts (quality gate, benchmarks, model conversion)
flatpak/         Flatpak manifest and offline sources
tweaks/          OCR benchmark datasets: screenshots with expected text
playground/hook/ console app for testing built hook plugins
```

`src/lib/bindings.ts` is generated by `tauri-specta` and committed, so the frontend builds
without running cargo first.

## Submodules

| Path | Upstream | Version | Used for |
| --- | --- | --- | --- |
| `modules/libopus` | [xiph/opus](https://github.com/xiph/opus) | `v1.6.1` | Built by `gr-opus` |
| `modules/MNN` | [alibaba/MNN](https://github.com/alibaba/MNN) | `3.6.2` (shallow) | Built by `gr-ocr-mnn` |
| `modules/rapidfuzz-cpp` | [rapidfuzz/rapidfuzz-cpp](https://github.com/rapidfuzz/rapidfuzz-cpp) | `v3.3.3-6-gb5830af` | Reference for the Rust port; not built |

## OCR models

The converted models in `resources/ocr-models/` are committed, so you don't need this to
build or run the app. `bun run convert:ocr-models` regenerates them from PaddleOCR's
PP-OCRv6 ONNX weights. The script builds `MNNConvert` from `modules/MNN` (do not use the
pip package) and needs Python with `onnx` and `numpy`.

## CI

Use **PR checks** as the only required GitHub Actions status on `main`. Every PR
gets a result. The final job checks the expected outcome of each job against the
[build plan](../bin/ci-plan.py), including skipped and cancelled builds.

The planner checks added and deleted paths, including both sides of renames.
Markdown files are ignored when selecting builds. Changes to `CHANGELOG.md`
also run the release preflight. Manual CI runs every suite and rehearses packages.

| When | Checks |
| --- | --- |
| Markdown only | Planner tests and required status, no builds |
| Only UI files, static assets, frontend configs, npm and Bun manifests or `flatpak/node-sources.json` | Offline source validation, frontend format, lint, type checks, coverage, production build and release fixtures |
| Only Rust files under `crates/` | Rust fmt, audit, deny, Linux and Windows Clippy, rustdoc, tests and binding regeneration |
| Mixed or unknown paths, Rust dependencies, generated bindings, workflows or packaging inputs | actionlint and Flatpak input checks before both suites |
| Tauri configs, NSIS or MSIX files, the Flatpak manifest, native modules, the toolchain, bundled resources, release scripts or packaging workflows change | Also build EXE, MSIX and Flatpak with a disposable updater key, verify the signature, Store version, Linux installation, update manifest and checksums |
| Rust dependencies change on main, Monday or manual **Rust cache** | Both platform suites, to fill the caches that PRs restore |
| Monday or manual **Dependency audit** | Rust checks and high or critical advisories in both Bun and npm lockfiles |
| New stable `vX.Y.Z` tag in GameReader-pl/GameReader | Rerun quality checks on the tagged commit and [publish a verified release](releasing.md) |

On Windows, stage the debug resources first. CI runs all Windows workspace
packages in three groups. The runtime tests run serially because parallel
execution can crash the test process. The adapter tests include a one-minute
check of the real preview timeouts. OCR timing diagnostics stay opt-in.

```powershell
cargo run -p xtask --locked -- build-hook
cargo test --locked -p gr-os -p gr-os-windows -- --include-ignored
cargo test --locked -p gr-hook-runtime-core -- --test-threads=1
cargo test --workspace --locked --no-fail-fast --exclude gr-os --exclude gr-os-windows --exclude gr-hook-runtime-core
```

Run **Actions → CI → Run workflow** to force every build on a selected branch.
The packaging rehearsal uses the first versioned section in `CHANGELOG.md` and
the release build recipes. It never publishes or requests production secrets.
PR packages expire after one day. The test EXE trusts only its temporary key.
Run it before tagging a release if packaging has not been rehearsed recently.
The release workflow also builds and verifies every package before publishing.
Use **Flatpak build** manually for a faster Linux-only run without LTO.
