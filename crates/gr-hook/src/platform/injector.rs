//! Spawning the sidecar injector — plainly, or through UAC when the game runs elevated.
//!
//! Both paths converge on the injector's exit code, because the elevated one has no stdio to
//! read (`ShellExecuteExW` cannot redirect it). The plain path additionally captures stderr,
//! which is where the injector's Win32 diagnostics go.

use std::path::Path;

use gr_core::SessionError;
use gr_hook_ipc::{INJECTOR_EXIT_ACCESS_DENIED, INJECTOR_EXIT_ALREADY_LOADED};

use super::{elevate, elevation, Plan};

/// What the injector did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Injected {
    /// The runtime DLL was loaded into the game by this run.
    Runtime,
    /// The runtime DLL was already mapped; the host reattaches to it over the pipe.
    AlreadyLoaded,
}

/// Load the runtime into the game, elevating if the game demands it.
pub async fn spawn(plan: &Plan) -> Result<Injected, SessionError> {
    // An already-elevated app can inject into an elevated game directly, and the plain path
    // gives us the injector's stderr — so only raise when we actually have to.
    if elevation::is_process_elevated(plan.pid) && !elevation::is_self_elevated() {
        tracing::info!(
            pid = plan.pid,
            "game runs as administrator; launching the injector elevated"
        );
        return spawn_elevated(plan).await;
    }

    match spawn_plain(plan).await {
        // The token check said "not elevated" but the kernel disagreed. Trust the kernel and
        // retry through UAC rather than failing the session.
        Err(SpawnFailure::AccessDenied) => {
            tracing::info!(
                pid = plan.pid,
                "injector was denied access to the game; retrying elevated"
            );
            spawn_elevated(plan).await
        }
        Err(SpawnFailure::Fatal(e)) => Err(e),
        Ok(injected) => Ok(injected),
    }
}

enum SpawnFailure {
    AccessDenied,
    Fatal(SessionError),
}

async fn spawn_plain(plan: &Plan) -> Result<Injected, SpawnFailure> {
    tracing::debug!(injector = %plan.injector_exe.display(), pid = plan.pid, "spawning hook injector");
    let output = tokio::process::Command::new(&plan.injector_exe)
        .arg("--pid")
        .arg(plan.pid.to_string())
        .arg("--runtime")
        .arg(&plan.runtime_dll)
        .output()
        .await
        .map_err(|e| {
            SpawnFailure::Fatal(SessionError::Provider(format!(
                "spawn injector {}: {e}",
                plan.injector_exe.display()
            )))
        })?;

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if !stderr.is_empty() {
        tracing::debug!(target: "gr_hook::injector", "{stderr}");
    }

    match output.status.code() {
        Some(0) => Ok(Injected::Runtime),
        Some(INJECTOR_EXIT_ALREADY_LOADED) => Ok(Injected::AlreadyLoaded),
        Some(INJECTOR_EXIT_ACCESS_DENIED) => Err(SpawnFailure::AccessDenied),
        _ => Err(SpawnFailure::Fatal(SessionError::Provider(
            failure_message(&plan.injector_exe, output.status.code(), &stderr),
        ))),
    }
}

async fn spawn_elevated(plan: &Plan) -> Result<Injected, SessionError> {
    let exe = plan.injector_exe.clone();
    let args = format!(
        "--pid {} --runtime \"{}\"",
        plan.pid,
        plan.runtime_dll.display()
    );
    let code = tokio::task::spawn_blocking(move || elevate::run_elevated(&exe, &args))
        .await
        .map_err(|e| SessionError::Provider(format!("elevated injector task panicked: {e}")))?
        .map_err(SessionError::Provider)?;

    match code {
        0 => Ok(Injected::Runtime),
        INJECTOR_EXIT_ALREADY_LOADED => Ok(Injected::AlreadyLoaded),
        INJECTOR_EXIT_ACCESS_DENIED => Err(SessionError::Provider(
            "even with administrator rights the injector could not open the game process — \
             an anti-cheat or protection driver is most likely blocking it"
                .to_owned(),
        )),
        // No stderr to attach: the elevated child's output goes nowhere.
        other => Err(SessionError::Provider(failure_message(
            &plan.injector_exe,
            Some(other),
            "",
        ))),
    }
}

fn failure_message(exe: &Path, code: Option<i32>, stderr: &str) -> String {
    let code = code.map_or_else(|| "no exit code".to_owned(), |c| format!("exit code {c}"));
    let detail = if stderr.is_empty() {
        String::new()
    } else {
        format!(": {stderr}")
    };
    format!("injector {} failed ({code}){detail}", exe.display())
}
