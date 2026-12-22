//! Turn a [`Vis3Build`] into validated absolute addresses, before anything is hooked.

use gr_hook_abi::HookError;

use super::build::Vis3Build;
use super::memory::read_u32;
use super::owners::SpeechOwners;
use super::signatures as sig;
use super::sites::{call_return, resolve};
use crate::PluginHost;

/// Largest plausible game object offset for the foreground slot.
const MAX_FOREGROUND_SLOT: u32 = 0x4000;

/// Every hook target and anchor, resolved and cross-checked.
#[derive(Debug, Clone, Copy)]
pub(super) struct Resolved {
    pub show_text: usize,
    pub update_text: usize,
    pub construct_text: usize,
    /// Return address of the background creator's constructor call.
    pub background_return: usize,
    pub movie_selector: usize,
    /// Return address of the decoder publication's `SDL_LockMutex` call.
    pub publish_return: usize,
    pub owners: SpeechOwners,
    pub subtitle_handler: usize,
}

pub(super) fn resolve_build(host: &PluginHost, build: &Vis3Build) -> Result<Resolved, HookError> {
    let base = host
        .module_base(build.module)
        .ok_or_else(|| HookError::not_found(format!("{} module not loaded", build.module)))?;
    let sites = &build.sites;
    let site = |rva, signature, label| resolve(host, base, rva, signature, label);

    let context = site(
        sites.foreground_slot_context,
        sig::FOREGROUND_SLOT_CONTEXT,
        "text context",
    )?;
    let construct_text = site(
        sites.construct_text,
        sig::CONSTRUCT_TEXT,
        "THText constructor",
    )?;
    let background_call = site(
        sites.background_construct_call,
        sig::BACKGROUND_CONSTRUCT_CALL,
        "background text creator",
    )?;
    let publish = site(sites.movie_publish, sig::MOVIE_PUBLISH, "movie publication")?;

    let foreground_slot = read_u32(host, context + sig::FOREGROUND_SLOT_OPERAND)
        .filter(|slot| (1..=MAX_FOREGROUND_SLOT).contains(slot))
        .ok_or_else(|| HookError::not_found("Visionaire: invalid foreground text slot offset"))?;

    Ok(Resolved {
        show_text: site(sites.show_text, sig::SHOW_TEXT, "show text")?,
        update_text: site(sites.update_text, sig::UPDATE_TEXT, "text update")?,
        construct_text,
        background_return: call_return(host, background_call, construct_text)?,
        movie_selector: site(sites.movie_selector, sig::MOVIE_SELECTOR, "movie selector")?,
        publish_return: publish + sig::MOVIE_PUBLISH_RETURN,
        owners: SpeechOwners {
            game_singleton: base + build.game_singleton_rva as usize,
            foreground_slot: foreground_slot as usize,
        },
        subtitle_handler: base + build.subtitle_handler_rva as usize,
    })
}
