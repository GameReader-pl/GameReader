//! x64 sidecar injector (`gr_hook_injector_x64.exe`): injects the x64 runtime DLL into a
//! 64-bit game. Built for `x86_64-pc-windows-msvc`. All logic lives in
//! [`gr_hook_injector_core`]; this is just the CLI entry point.

fn main() {
    gr_hook_injector_core::run_cli("gr-hook-injector-x64");
}
