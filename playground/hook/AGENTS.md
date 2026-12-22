# Hook playground

Read `../../CONSTITUTION.md` first. This is an independent Windows console app for
testing built GameReader hook plugins, without a `.gr` archive, voice pack, database,
OCR, audio, frontend, or Tauri. Keep changes inside `playground/hook` unless the user
explicitly requests changes to the shared hook subsystem.

## Existing crates are the implementation

- `gr-hook::arch_of_dll` detects x86/x64 from the plugin PE header.
- `gr-hook::HookSubtitleProvider` owns process validation, named pipes, runtime
  reattachment, injector selection, elevation, and runtime/plugin diagnostics.
- `gr-core::{DetectionSink, SubtitleProvider}` connect that provider to console stdout.
- Do not duplicate injection, IPC, Win32 process discovery, ABI loading, or hook code here.
- The local `[workspace]` keeps this developer binary out of the application workspace
  and installers. Its `Cargo.lock` belongs here. Do not add it to the root workspace.

## CLI instructions for AI agents (PowerShell, from repository root)

1. Build the existing runtime/injector resources for both game architectures:

   ```powershell
   cargo run -p xtask -- build-hook
   ```

   This writes `target/hook-resources/hook/runtime/*.dll` and
   `target/hook-resources/hook/injectors/*.exe`. Reuse these artifacts if already built.
   `--release` can be added for release machinery; the resource paths stay the same.

2. Build the desired plugin with the game's architecture. Example (Well Dweller, x64):

   ```powershell
   cargo build -p gr-hook-plugin-well-dweller --target x86_64-pc-windows-msvc
   ```

   Confirm the actual package and library names in the plugin's `Cargo.toml`.
   x86 plugins use `--target i686-pc-windows-msvc`. No packaging/manifest step is needed.

3. Start the game and obtain its actual process ID, not the launcher's:

   ```powershell
   Get-Process WellDweller | Select-Object Id, ProcessName, Path
   ```

4. Run the playground (replace `1234` with the PID):

   ```powershell
   cargo run --manifest-path playground/hook/Cargo.toml -- --pid 1234 --plugin target/x86_64-pc-windows-msvc/debug/well_dweller_plugin_x64.dll
   ```

   `--resources <DIR>` overrides the default absolute repository-relative
   `target/hook-resources/hook` directory. That directory contains `runtime/` and
   `injectors/`. `--help` works without a running game.

### A New Beginning — Final Cut (GOG, x86)

```powershell
cargo build -p gr-hook-plugin-a-new-beginning-final-cut --target i686-pc-windows-msvc
Get-Process anb | Select-Object Id, ProcessName, Path
cargo run --manifest-path playground/hook/Cargo.toml -- --pid 1234 --plugin target/i686-pc-windows-msvc/debug/a_new_beginning_final_cut_plugin_x86.dll
```

The supplied GOG install is `D:\Games\GOG\A New Beginning - Final Cut\anb.exe`.
Use its current PID each time. It can capture both in-game speech and movie subtitles.

### Give the user a visible console

**Always run this app against a real game in a console window the user can see.**
Never leave the hook console running only in an internal agent terminal or a hidden
background process. Internal terminals are suitable for builds and automated tests,
but do not satisfy a request to run the playground. Build the CLI, then start its
executable in a new visible window:

```powershell
cargo build --manifest-path playground/hook/Cargo.toml --locked
$hookRoot = (Get-Location).Path
$env:RUST_LOG = 'info'
Start-Process -FilePath "$hookRoot\playground\hook\target\debug\hook-playground.exe" -ArgumentList @('--pid', '1234', '--plugin', "$hookRoot\target\i686-pc-windows-msvc\debug\a_new_beginning_final_cut_plugin_x86.dll") -WorkingDirectory $hookRoot -WindowStyle Normal
```

Replace `1234` with the current game PID. Stop any existing playground connection to
that PID first. Setting `RUST_LOG=info` matters: the agent environment may otherwise
inherit `warn`, hiding successful attachment and `hook runtime ready` messages.
Keep the console visible throughout the run, with subtitles and diagnostics readable
to the user. Do not use `-WindowStyle Hidden` or treat internal captured output as a
replacement for the visible console.

## Console and automation

- The program connects immediately. Every subtitle prints to stdout, without matching,
  deduplication, or requiring subtitle text/audio assets. Diagnostics go to stderr.
- Wait for `hook runtime ready` in stderr before assessing subtitle capture. Errors
  reported by the plugin/runtime also appear in stderr; the existing provider does
  not turn every runtime error into a failing process exit code.
- `stop` disconnects; `start` reattaches to the **same** resident plugin; `quit`/`exit`/`q`
  or Ctrl+C exits. Game closure/pipe EOF ends the CLI. Stdin EOF alone leaves capture
  running, so agents can use redirected stdin and still collect subtitles.
- To automate, start the CLI as a child process with redirected stdin/stdout/stderr,
  read both output streams concurrently, write `quit\n` to stdin, and await exit.
  Avoid blocking on a single stream while the other stream can fill up.
- Capture text with PowerShell redirection, for example:

  ```powershell
  cargo run --manifest-path playground/hook/Cargo.toml -- --pid 1234 --plugin "C:\hooks\plugin.dll" > playground/hook/target/subtitles.txt
  ```

- The plugin is copied into `target/snapshots/<GUID>/plugin.dll` inside this app before
  injection, so the original built DLL remains available for rebuilding. Copies stay
  on disk: the game may still map them after the console exits. Delete snapshots only
  after closing the affected games. Never delete another running agent's snapshots.
- **A game process keeps the first plugin it loads.** A GUID filename bypasses the
  Windows source-file lock, but cannot bypass the existing runtime's `abi_stable`
  root-module cache and persistent detours. To test changed plugin code, close the
  game, rebuild the plugin, start the game, obtain its new PID, and run the CLI again.
  Reattaching from another console does not load a new plugin, even at a different path.
- Do not run GameReader and this CLI against the same PID concurrently: they share
  `\\.\pipe\gr_hook_<pid>`. If GameReader previously hooked the game, restart the game
  before testing a different plugin here. Elevated games may trigger the production
  injector's UAC prompt.

## Files and verification

Keep `main.rs` as the entry point; arguments, snapshot copying, stdin, console sink,
and running-provider lifecycle each have their own module. This app forbids unsafe Rust.

```powershell
cargo fmt --manifest-path playground/hook/Cargo.toml --check
cargo test --manifest-path playground/hook/Cargo.toml --locked
cargo clippy --manifest-path playground/hook/Cargo.toml --all-targets --locked -- -D warnings
cargo run --manifest-path playground/hook/Cargo.toml --locked -- --help
```

The Windows integration test uses a fake runtime pipe client and the real CLI/provider
to check subtitle stdout, diagnostic stderr, disconnect/reattach, and clean shutdown.
It does not inject code into a game. Verify capture in the intended real game manually.
