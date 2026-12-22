//! The runtime's outer loop: connect to a host session, serve it, and when it goes away wait
//! for the next one. Runs on the bootstrap thread for the rest of the game's life.
//!
//! This is what makes a second HOOK session work without relaunching the game. Injection can
//! only ever bootstrap us **once** — `LoadLibraryW` on an already-mapped DLL returns the
//! existing module without re-running `DLL_PROCESS_ATTACH` — so the runtime, not the
//! injector, is what has to be reusable.
//!
//! **No error is fatal.** Anything that ends a session is reported (over the pipe when it is
//! still open, always to the fallback log) and then we go back to waiting. A failure that
//! killed this thread would leave the game hosting a runtime that can never be reached again,
//! recoverable only by restarting the game.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gr_hook_abi::abi_stable::sabi_trait::TD_Opaque;
use gr_hook_abi::HostServices_TO;
use gr_hook_ipc::{pipe_name, HookMessage};

use crate::detours::{DetourEngine, InlineDetourEngine};
use crate::host::HostServicesImpl;
use crate::init::fallback_log;
use crate::pipe_client::PipeClient;
use crate::plugin_slot::PluginSlot;

/// If the very first host connection has not landed by then, write the fallback log so a host
/// that times out can echo our reason. We keep waiting either way.
const FIRST_CONNECT_HINT_AFTER: Duration = Duration::from_secs(4);

/// How long to wait for the host's `Init` line once it has connected. The host writes it
/// immediately after accepting, so this only has to cover scheduling noise.
const INIT_TIMEOUT: Duration = Duration::from_secs(10);

/// Serve host sessions until the game exits.
pub fn serve(pid: u32) -> ! {
    let pipe = Arc::new(PipeClient::new());
    let detours: Arc<dyn DetourEngine> = Arc::new(InlineDetourEngine::new());
    let name = pipe_name(pid);
    let mut slot = PluginSlot::new();
    let started = Instant::now();
    let mut served_any = false;
    let log_failure = |error: &io::Error| {
        fallback_log(&format!(
            "could not connect to host pipe `{name}` yet: {error}; waiting"
        ));
    };

    loop {
        if !served_any && started.elapsed() < FIRST_CONNECT_HINT_AFTER {
            // Bounded first, so a host waiting on us gets its diagnostic promptly.
            if let Err(error) = pipe.connect(&name) {
                log_failure(&error);
                pipe.reconnect_blocking(&name, log_failure);
            }
        } else {
            pipe.reconnect_blocking(&name, log_failure);
        }
        served_any = true;

        if let Err(message) = serve_one(&pipe, &detours, &mut slot) {
            pipe.send(&HookMessage::Error {
                message: message.clone(),
            });
            fallback_log(&message);
        }
        pipe.disconnect();
    }
}

/// Serve one host session: read its `Init`, make sure the plugin is loaded and hooked, report
/// `Ready`, then wait until the host disconnects.
fn serve_one(
    pipe: &Arc<PipeClient>,
    detours: &Arc<dyn DetourEngine>,
    slot: &mut PluginSlot,
) -> Result<(), String> {
    let init_line = pipe
        .recv_line_within(INIT_TIMEOUT)
        .ok_or_else(|| "host closed pipe before sending init config".to_owned())?;
    let (plugin_dll_path, label) = match HookMessage::decode_line(&init_line) {
        Ok(HookMessage::Init {
            plugin_dll_path,
            label,
        }) => (plugin_dll_path, label),
        Ok(other) => return Err(format!("expected init message, got {other:?}")),
        Err(e) => return Err(format!("bad init message `{init_line}`: {e}")),
    };

    let detours = Arc::clone(detours);
    let pipe_for_host = Arc::clone(pipe);
    slot.ensure_loaded(
        &plugin_dll_path,
        move || {
            HostServices_TO::from_value(
                HostServicesImpl::new(detours, pipe_for_host, label),
                TD_Opaque,
            )
        },
        pipe,
    )?;
    slot.ensure_installed(pipe)?;

    pipe.send(&HookMessage::Ready);

    // Idle until the pipe breaks — the "session stopped" (or "host died") signal, which needs
    // no wire message. This must never hold an outstanding read: from here on the plugin's
    // detours are live and emit subtitles from the *game's* threads, and a pending `ReadFile`
    // on this same synchronous handle would block their `WriteFile` and hang the game.
    pipe.wait_for_disconnect();
    Ok(())
}
