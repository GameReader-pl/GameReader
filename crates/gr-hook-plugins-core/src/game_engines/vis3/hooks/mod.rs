//! Native detours (x86 Windows only). Every hook targets a function entry; caller anchors
//! are read, never patched.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

use gr_hook_abi::HookError;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

use super::build::Vis3Build;
use super::capture::Capture;
use super::resolve::resolve_build;
use crate::{PluginHost, TrampolineSlot};

mod asm;
mod movie;
mod text;

static CAPTURE: OnceLock<Capture> = OnceLock::new();

/// Resolve every site of `build`, then hook speech and movie subtitles.
///
/// Nothing is patched until every site resolved, and hooks installed by an earlier failed
/// attempt are kept and skipped, so the runtime's install retries never patch twice.
pub fn install(host: &'static PluginHost, build: &Vis3Build) -> Result<(), HookError> {
    let sites = resolve_build(host, build)?;
    let lock_mutex = sdl_lock_mutex()?;
    CAPTURE.get_or_init(|| Capture::new(host, sites.owners, sites.subtitle_handler));
    text::set_background_return(sites.background_return);
    movie::set_publish_return(sites.publish_return);

    // Show first: the update hook relies on its depth tracking.
    hook(
        host,
        &text::SHOW,
        sites.show_text,
        text::on_show as *const () as usize,
        "show text",
    )?;
    hook(
        host,
        &text::UPDATE,
        sites.update_text,
        text::on_update as *const () as usize,
        "text update",
    )?;
    let router = text::construct_router as *const () as usize;
    hook(
        host,
        &text::CONSTRUCT,
        sites.construct_text,
        router,
        "THText constructor",
    )?;
    let lock = movie::lock_mutex_shim as *const () as usize;
    hook(host, &movie::LOCK_MUTEX, lock_mutex, lock, "SDL_LockMutex")?;
    let selector = movie::selector_shim as *const () as usize;
    hook(
        host,
        &movie::SELECTOR,
        sites.movie_selector,
        selector,
        "movie selector",
    )?;
    host.info(&format!(
        "Visionaire: {} speech and movie subtitle hooks ready (foreground slot {:#x})",
        build.module, sites.owners.foreground_slot
    ));
    Ok(())
}

fn hook(
    host: &PluginHost,
    slot: &TrampolineSlot,
    target: usize,
    detour: usize,
    label: &str,
) -> Result<(), HookError> {
    if !slot.is_set() {
        slot.set(host.install_detour(target, detour)?);
        host.info(&format!("Visionaire: {label} hooked at {target:#x}"));
    }
    Ok(())
}

fn sdl_lock_mutex() -> Result<usize, HookError> {
    // SAFETY: NUL-terminated names; neither call loads a module.
    let lock = unsafe {
        let module = GetModuleHandleA(c"SDL2.dll".as_ptr().cast());
        if module.is_null() {
            return Err(HookError::not_found("SDL2.dll not loaded"));
        }
        GetProcAddress(module, c"SDL_LockMutex".as_ptr().cast())
    };
    lock.map(|function| function as usize)
        .ok_or_else(|| HookError::not_found("SDL2.dll does not export SDL_LockMutex"))
}

/// Run hook work against the shared capture state. A panic must never unwind into the game.
fn guard(work: impl FnOnce(&Capture)) {
    if let Some(capture) = CAPTURE.get() {
        let _ = catch_unwind(AssertUnwindSafe(|| work(capture)));
    }
}
