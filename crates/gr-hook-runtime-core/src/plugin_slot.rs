//! The process's single plugin, and the rule that it stays that way.
//!
//! A game process can host **exactly one** plugin, and the first `Init` wins:
//!
//! - `abi_stable`'s `RootModule::load_from` is `statics.root_mod.try_init(…)`, so a second
//!   `load_from_file` with a *different* path silently returns the **first** library's root
//!   module — the new path is ignored, with no error.
//! - Plugins keep their host handle in a process-global `OnceLock` ("first load in the
//!   process wins"), and the detour engine refuses a target it has already patched, so a
//!   second `install()` reports `already detoured` rather than re-hooking anything.
//!
//! So when a later session names a different plugin path, the slot reattaches to what is
//! already installed and warns. In practice that path difference is benign: two voice packs
//! for the same game ship the same plugin binary staged under their own pack directories.
//!
//! For the same reason `GamePlugin::uninstall` is never called here. Detour teardown and
//! re-installation is the fragile part — it is what the retry ladder below exists for — and
//! keeping the hooks live across sessions is exactly what makes a reattach cheap.

use std::path::Path;
use std::thread;
use std::time::Duration;

use gr_hook_abi::abi_stable::std_types::RResult;
use gr_hook_abi::{GamePluginBox, HookPluginModRef, HostServicesBox};
use gr_hook_ipc::{HookMessage, LogLevel};

use crate::pipe_client::PipeClient;
use crate::plugin_loader::load_plugin;

/// Cumulative ~26s window for the plugin to find its targets while engine modules map in.
const INSTALL_RETRY_DELAYS_MS: &[u64] = &[1000, 2000, 3000, 5000, 5000, 5000, 5000];

/// What [`PluginSlot::ensure_loaded`] should do about the plugin path a session asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginAction {
    /// Nothing is loaded yet — load this one.
    Load,
    /// The requested plugin is the one already loaded.
    Reuse,
    /// A different path was requested, but only one plugin can live here. Reuse and warn.
    ReuseDespitePathChange,
}

/// Decide what to do about `requested` given what is already `loaded`.
///
/// Paths compare case-insensitively because Windows paths do.
pub(crate) fn decide(loaded: Option<&str>, requested: &str) -> PluginAction {
    match loaded {
        None => PluginAction::Load,
        Some(current) if current.eq_ignore_ascii_case(requested) => PluginAction::Reuse,
        Some(_) => PluginAction::ReuseDespitePathChange,
    }
}

enum State {
    Empty,
    Loaded {
        path: String,
        /// Kept alive for the plugin's lifetime; the plugin borrows from this library.
        _root: HookPluginModRef,
        plugin: GamePluginBox,
        installed: bool,
    },
}

/// Holds the process's plugin across host sessions.
pub struct PluginSlot {
    state: State,
}

impl Default for PluginSlot {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginSlot {
    pub fn new() -> Self {
        Self {
            state: State::Empty,
        }
    }

    /// Make sure a plugin is loaded, loading the one at `plugin_dll_path` if the slot is
    /// still empty. `host` is only called when a load actually happens — building the host
    /// services hands ownership to the plugin, so it must not be constructed speculatively.
    pub fn ensure_loaded(
        &mut self,
        plugin_dll_path: &str,
        host: impl FnOnce() -> HostServicesBox,
        pipe: &PipeClient,
    ) -> Result<(), String> {
        match decide(self.loaded_path(), plugin_dll_path) {
            PluginAction::Reuse => Ok(()),
            PluginAction::ReuseDespitePathChange => {
                let loaded = self.loaded_path().unwrap_or_default().to_owned();
                pipe.send(&HookMessage::Log {
                    level: LogLevel::Warn,
                    message: format!(
                        "reattached with a different plugin path (loaded `{loaded}`, requested \
                         `{plugin_dll_path}`); keeping the already-installed plugin — a game \
                         process can host only one plugin, so restart the game to switch"
                    ),
                });
                Ok(())
            }
            PluginAction::Load => {
                let (root, plugin) =
                    load_plugin(Path::new(plugin_dll_path), host()).map_err(|e| e.to_string())?;
                self.state = State::Loaded {
                    path: plugin_dll_path.to_owned(),
                    _root: root,
                    plugin,
                    installed: false,
                };
                Ok(())
            }
        }
    }

    /// Install the plugin's hooks, retrying while the game's engine modules map in.
    ///
    /// A no-op once the hooks are in: they stay installed between sessions, so reattaching
    /// costs nothing and never risks a re-hook.
    pub fn ensure_installed(&mut self, pipe: &PipeClient) -> Result<(), String> {
        let State::Loaded {
            plugin, installed, ..
        } = &mut self.state
        else {
            return Err("no plugin loaded".to_owned());
        };

        if *installed {
            pipe.send(&HookMessage::Log {
                level: LogLevel::Info,
                message: "plugin already installed; reattached to a new host session".to_owned(),
            });
            return Ok(());
        }

        let mut last_err: Option<String> = None;
        for (attempt, delay) in INSTALL_RETRY_DELAYS_MS.iter().enumerate() {
            match plugin.install() {
                RResult::ROk(()) => {
                    *installed = true;
                    return Ok(());
                }
                RResult::RErr(e) => {
                    let message = e.to_string();
                    pipe.send(&HookMessage::Log {
                        level: LogLevel::Warn,
                        message: format!("install attempt {} failed: {message}", attempt + 1),
                    });
                    last_err = Some(message);
                    thread::sleep(Duration::from_millis(*delay));
                }
            }
        }

        Err(last_err.unwrap_or_else(|| "plugin install failed".to_owned()))
    }

    fn loaded_path(&self) -> Option<&str> {
        match &self.state {
            State::Empty => None,
            State::Loaded { path, .. } => Some(path.as_str()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{decide, PluginAction};

    #[test]
    fn empty_slot_loads() {
        assert_eq!(decide(None, r"C:\packs\a\rdr2.dll"), PluginAction::Load);
    }

    #[test]
    fn same_path_reuses() {
        let path = r"C:\packs\a\rdr2.dll";
        assert_eq!(decide(Some(path), path), PluginAction::Reuse);
    }

    #[test]
    fn path_comparison_ignores_case() {
        assert_eq!(
            decide(Some(r"C:\Packs\A\RDR2.DLL"), r"c:\packs\a\rdr2.dll"),
            PluginAction::Reuse
        );
    }

    #[test]
    fn different_path_reuses_but_flags_it() {
        assert_eq!(
            decide(Some(r"C:\packs\a\rdr2.dll"), r"C:\packs\b\rdr2.dll"),
            PluginAction::ReuseDespitePathChange
        );
    }
}
