//! x86 sidecar injector (`gr_hook_injector_x86.exe`): injects the x86 runtime DLL into a
//! 32-bit game (including under WOW64 / Windows-on-ARM x86 emulation). Built for
//! `i686-pc-windows-msvc`. All logic lives in [`gr_hook_injector_core`].

fn main() {
    gr_hook_injector_core::run_cli("gr-hook-injector-x86");
}
