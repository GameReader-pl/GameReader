//! Windows host orchestration: resolve the plan against the chosen game pid, create the
//! pipe, reattach to a runtime that is already in the game (or inject one — elevated if the
//! game demands it), hand it its `Init` config over the pipe, then pump subtitles.
//!
//! Injection can bootstrap the runtime only **once** per game process: a second
//! `LoadLibraryW` on an already-mapped DLL returns the existing module without re-running
//! `DLL_PROCESS_ATTACH`. So the runtime stays resident and keeps listening for the next
//! session, and the host's first move is to check whether it is already there.

mod elevate;
mod elevation;
mod injector;
mod pipe;
mod pipe_security;
mod proc;
mod rights;
mod server;
mod token;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gr_core::{DetectionSink, SessionError};
use gr_hook_ipc::{pipe_name, HookMessage};
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;

use crate::config::HookConfig;
use injector::Injected;
use rights::Rights;

/// How long to wait for a runtime that is *already in the game* to notice our new pipe. It
/// polls twice a second, so this only has to cover a poll interval plus scheduling noise —
/// and it is spent on every genuine first injection, so it stays short.
const REATTACH_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// How long to wait for a freshly injected runtime to connect back before giving up. Covers
/// the runtime's plugin-install ladder (~26s) with margin.
const RUNTIME_CONNECT_TIMEOUT: Duration = Duration::from_secs(35);

/// Everything resolved before injection.
pub(crate) struct Plan {
    pub(crate) pid: u32,
    pub(crate) runtime_dll: PathBuf,
    pub(crate) injector_exe: PathBuf,
    plugin_dll: PathBuf,
    label: String,
}

/// How the runtime got to be on the other end of the pipe. Logged, so a support log shows
/// whether a session injected or reused what was already in the game.
#[derive(Debug, Clone, Copy)]
enum Attachment {
    /// It was already resident and answered.
    Reattached,
    /// We loaded it just now.
    Injected,
}

/// Run the hook provider to completion: it returns when the session stops the provider, or
/// when the runtime disconnects (game closed).
pub async fn run(
    config: &HookConfig,
    sink: Arc<dyn DetectionSink>,
    shutdown: watch::Receiver<bool>,
) -> Result<(), SessionError> {
    // Discovery, process lookup, arch detection, and DLL extraction are blocking fs/Win32
    // work; do it off the async runtime.
    let owned = config.clone();
    let plan = tokio::task::spawn_blocking(move || resolve_plan(&owned))
        .await
        .map_err(|e| SessionError::Provider(format!("hook setup task panicked: {e}")))??;

    let pipe = pipe_name(plan.pid);
    let rights = Rights::of(plan.pid);
    let mut server = server::create(&pipe, rights.client_sid()?).await?;
    tracing::debug!(
        pid = plan.pid,
        pipe = %pipe,
        host_elevated = ?rights.host_elevated,
        game_elevated = ?rights.game_elevated,
        same_account = ?rights.same_account(),
        "hook pipe server created"
    );

    // A runtime left behind by an earlier session is polling for exactly this pipe, so its
    // silence is the only "do we need to inject?" test that needs no privileges — which
    // matters for elevated games, where injecting means a UAC prompt.
    let attachment = match tokio::time::timeout(REATTACH_PROBE_TIMEOUT, server.connect()).await {
        Ok(Ok(())) => {
            tracing::info!(
                pid = plan.pid,
                "reattached to the runtime already in the game"
            );
            Attachment::Reattached
        }
        Ok(Err(e)) => {
            return Err(SessionError::Provider(format!(
                "await hook runtime connection: {e}"
            )))
        }
        Err(_) => attach_by_injecting(&plan, &rights, &server).await?,
    };

    tracing::info!(pid = plan.pid, label = %plan.label, ?attachment, "hook runtime connected");

    // Hand the runtime its bootstrap config as the first pipe line, then stream subtitles
    // until the session stops or the runtime disconnects.
    let init = HookMessage::Init {
        plugin_dll_path: plan.plugin_dll.to_string_lossy().into_owned(),
        label: plan.label.clone(),
    };
    let line = init
        .encode_line()
        .map_err(|e| SessionError::Provider(format!("encode init message: {e}")))?;
    server
        .write_all(line.as_bytes())
        .await
        .map_err(|e| SessionError::Provider(format!("send init message: {e}")))?;

    pipe::pump(server, sink, shutdown).await;
    Ok(())
}

/// Nothing answered the probe: load the runtime and wait for it to call back.
async fn attach_by_injecting(
    plan: &Plan,
    rights: &Rights,
    server: &tokio::net::windows::named_pipe::NamedPipeServer,
) -> Result<Attachment, SessionError> {
    let injected = injector::spawn(plan).await?;
    tracing::debug!(
        pid = plan.pid,
        ?injected,
        "hook injector finished; awaiting runtime connection"
    );

    match tokio::time::timeout(RUNTIME_CONNECT_TIMEOUT, server.connect()).await {
        Ok(Ok(())) => Ok(match injected {
            Injected::Runtime => Attachment::Injected,
            Injected::AlreadyLoaded => Attachment::Reattached,
        }),
        Ok(Err(e)) => Err(SessionError::Provider(format!(
            "await hook runtime connection: {e}"
        ))),
        Err(_) => Err(connect_timeout_error(plan, rights, injected)),
    }
}

fn connect_timeout_error(plan: &Plan, rights: &Rights, injected: Injected) -> SessionError {
    let seconds = RUNTIME_CONNECT_TIMEOUT.as_secs();
    let runtime_log = runtime_fallback_log(plan.pid).unwrap_or_default();
    let hint = if runtime_log.is_empty() {
        String::new()
    } else {
        format!("; runtime log: {runtime_log}")
    };
    let message = match injected {
        // The one state we cannot recover from in-process: a runtime is resident but does not
        // answer, which is what an app update mid-game leaves behind.
        Injected::AlreadyLoaded => format!(
            "a hook runtime is already loaded in the game but did not respond within \
             {seconds}s — if GameReader was updated after the game started, restart the game \
             and try again{hint}"
        ),
        Injected::Runtime => format!(
            "hook runtime did not connect within {seconds}s (injected but no callback){}{hint}",
            rights.refusal_advice(&runtime_log)
        ),
    };
    SessionError::Provider(message)
}

/// Best-effort read of the runtime's fallback log (`%TEMP%\gr_hook_runtime_<pid>.log`) so a
/// connect timeout can echo the runtime's own reason when the two temp dirs happen to match.
fn runtime_fallback_log(pid: u32) -> Option<String> {
    let path = std::env::temp_dir().join(format!("gr_hook_runtime_{pid}.log"));
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn resolve_plan(config: &HookConfig) -> Result<Plan, SessionError> {
    // Target exactly the process that owns the window the user chose (resolved by the
    // caller from the capture target's HWND), not a name re-lookup that could match the
    // wrong instance/helper.
    let pid = config.pid;

    // The injected runtime + plugin are arch-specific: the plugin's arch (sniffed at
    // install) must match the running game, or the injection can't take.
    //
    // Being denied the read is not terminal. `config.arch` is already authoritative (sniffed
    // from the plugin's PE at install), the reattach probe below needs no privileges at all,
    // and `injector::spawn` owns both the UAC retry and the "even elevated, an anti-cheat is
    // blocking it" message. Failing here would rob a protected game of all three — so only a
    // positively-read *mismatch* rejects the session; a genuinely dead pid still reports as
    // gone.
    match proc::process_arch(pid) {
        Ok(detected) if detected != config.arch => {
            return Err(SessionError::Provider(format!(
                "plugin is {} but the game process is {}",
                config.arch.as_str(),
                detected.as_str()
            )));
        }
        Ok(_) => {}
        Err(proc::ProcessArchError::AccessDenied) => tracing::info!(
            pid,
            arch = config.arch.as_str(),
            "cannot read the game process arch (access denied); trusting the plugin's arch \
             and leaving privileges to the reattach probe / injector"
        ),
        Err(proc::ProcessArchError::NotFound) => {
            return Err(SessionError::Provider(format!(
                "game process {pid} is no longer running"
            )));
        }
    }

    if !config.plugin_dll.is_file() {
        return Err(SessionError::Provider(format!(
            "plugin DLL missing: {}",
            config.plugin_dll.display()
        )));
    }

    let runtime_dll = config
        .runtime_dir
        .join(format!("gr_hook_runtime_{}.dll", config.arch.as_str()));
    if !runtime_dll.is_file() {
        return Err(SessionError::Provider(format!(
            "runtime DLL missing: {}",
            runtime_dll.display()
        )));
    }
    let injector_exe = config
        .injector_dir
        .join(format!("gr_hook_injector_{}.exe", config.arch.as_str()));
    if !injector_exe.is_file() {
        return Err(SessionError::Provider(format!(
            "injector missing: {}",
            injector_exe.display()
        )));
    }

    // The game (and an elevated injector) open these files from outside the app, so they
    // must sit where such a process may read them — not the case for a Store install, whose
    // runtime and injector ship in `WindowsApps`. The plugin is not published: it lives in
    // the voice-pack library, which the composition root already keeps somewhere readable,
    // and copying every pack's `plugin.dll` into one directory would make them indistinct.
    let publish = |source: &Path| {
        config.payloads.publish(source).map_err(|e| {
            SessionError::Provider(format!(
                "could not prepare {} for the game: {e}",
                source.display()
            ))
        })
    };
    let runtime_dll = publish(&runtime_dll)?;
    let injector_exe = publish(&injector_exe)?;
    let plugin_dll = config.plugin_dll.clone();

    tracing::info!(
        pid,
        label = %config.label,
        arch = %config.arch.as_str(),
        runtime = %runtime_dll.display(),
        plugin = %plugin_dll.display(),
        "resolved hook plan"
    );
    Ok(Plan {
        pid,
        runtime_dll,
        injector_exe,
        plugin_dll,
        label: config.label.clone(),
    })
}
