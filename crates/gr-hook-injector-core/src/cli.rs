//! The injector's command line and the one operation it performs.

use std::path::PathBuf;

use clap::Parser;
use gr_hook_ipc::{INJECTOR_EXIT_ACCESS_DENIED, INJECTOR_EXIT_ALREADY_LOADED};

use crate::error::InjectError;
use crate::inject::inject;
use crate::modules;

/// Injector command line. Both arch binaries share this.
#[derive(Parser, Debug)]
#[command(
    name = "gr-hook-injector",
    about = "Injects the gr-hook runtime DLL into a target game process (same-arch)."
)]
pub struct Args {
    /// Process id of the target game.
    #[arg(long)]
    pub pid: u32,

    /// Path to the arch-matched runtime DLL to inject (e.g. `gr_hook_runtime_x64.dll`).
    #[arg(long)]
    pub runtime: PathBuf,
}

/// What [`run`] actually did. Both outcomes are success; the caller maps them onto distinct
/// process exit codes so the host can tell them apart even when it launched us elevated and
/// therefore has no stdio to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InjectOutcome {
    /// The runtime DLL was loaded into the target by this run.
    Injected,
    /// The runtime DLL was already mapped in the target; nothing was done.
    AlreadyLoaded,
}

/// Load the runtime DLL named by `args` into the target process, unless it is already there.
///
/// Returns once the remote `LoadLibraryW` has completed (the runtime's `DllMain` spawns its
/// own bootstrap thread, so this returns promptly); the injector process can then exit while
/// the runtime keeps running in-game.
pub fn run(args: Args) -> Result<InjectOutcome, InjectError> {
    if !args.runtime.is_file() {
        return Err(InjectError::other(format!(
            "runtime DLL not found: {}",
            args.runtime.display()
        )));
    }

    let file_name = args
        .runtime
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| InjectError::other("runtime DLL path has no file name"))?;

    match modules::is_module_loaded(args.pid, file_name) {
        Ok(true) => return Ok(InjectOutcome::AlreadyLoaded),
        Ok(false) => {}
        // Not being able to look is no reason to refuse: `LoadLibraryW` on an already-mapped
        // DLL just bumps its refcount, so injecting anyway is safe.
        Err(e) => eprintln!("gr-hook-injector: module snapshot failed ({e}); injecting anyway"),
    }

    inject(args.pid, &args.runtime).map(|()| InjectOutcome::Injected)
}

/// The whole body of both arch binaries' `main`: parse, [`run`], and exit with the code the
/// host branches on. Lives here so the exit-code mapping has exactly one definition.
///
/// `program` only prefixes the stderr diagnostic (`gr-hook-injector-x64` / `-x86`).
pub fn run_cli(program: &str) -> ! {
    let args = Args::parse();
    match run(args) {
        Ok(InjectOutcome::Injected) => std::process::exit(0),
        Ok(InjectOutcome::AlreadyLoaded) => std::process::exit(INJECTOR_EXIT_ALREADY_LOADED),
        Err(InjectError::AccessDenied(message)) => {
            eprintln!("{program}: {message}");
            std::process::exit(INJECTOR_EXIT_ACCESS_DENIED);
        }
        Err(e) => {
            eprintln!("{program}: {e}");
            std::process::exit(1);
        }
    }
}
