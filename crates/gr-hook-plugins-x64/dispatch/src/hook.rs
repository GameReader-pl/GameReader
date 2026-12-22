//! Detours and install policy.
//!
//! Every hooked function takes at most three register arguments, so each detour forwards
//! all four Windows x64 argument registers and RAX unchanged: the original sees exactly
//! what the game passed and the game sees exactly what the original returned.
//!
//! `UpdateOnWidget` is the exception: it also takes two floats (XMM2/XMM3), so its detour
//! declares them and passes them through.
//!
//! The two subtitle sources install independently. A retry (the runtime re-runs `install`
//! for ~26 s) skips whatever already went in, because the detour engine refuses to patch a
//! target twice.

use core::cell::Cell;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::panic::{catch_unwind, AssertUnwindSafe};

use gr_hook_abi::{HookError, LogLevel};
use gr_hook_plugins_core::game_engines::ue4::{
    constructor_body, is_plausible_text, read_ftext, read_local_fstring, Unreal4Engine,
};
use gr_hook_plugins_core::{PluginHost, TrampolineSlot};

use crate::build::{
    ADD_SUBTITLE, CARD_CLASS, CARD_TEXT_FUNCTION, CARD_TEXT_LOCAL, MODULE, PINNED_CARD_START,
    PINNED_CARD_TEXT, SUBTITLE_FUNNEL, SUBTITLE_PROGRESS,
};
use crate::card::{card_line, CardGate};
use crate::cutscene::CutsceneLines;
use crate::plugin::HOST;

type Native = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
/// `UpdateOnWidget(widget, id, elapsed, duration)`: the floats travel in XMM2/XMM3.
type Progress = unsafe extern "system" fn(usize, usize, f32, f32) -> usize;

static FUNNEL: TrampolineSlot = TrampolineSlot::new();
static ADD: TrampolineSlot = TrampolineSlot::new();
static PROGRESS: TrampolineSlot = TrampolineSlot::new();
static CARD_START: TrampolineSlot = TrampolineSlot::new();
static CARD_TEXT: TrampolineSlot = TrampolineSlot::new();
static CARD: CardGate = CardGate::new();
static CUTSCENE: CutsceneLines = CutsceneLines::new();
/// Both `AddSubtitle` and the progress event are hooked, so cutscene lines can wait for
/// confirmation. Otherwise every line is spoken when shown (sweeps may then repeat).
static CONFIRMING: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Inside `AddSubtitle` on this thread: the line being shown is on screen at once.
    static DIRECT: Cell<bool> = const { Cell::new(false) };
}

/// Install attempts that wait for reflection (the engine may still be booting) before the
/// card falls back to this build's pinned addresses.
const CARD_REFLECTION_ATTEMPTS: u32 = 3;
static CARD_ATTEMPTS: AtomicU32 = AtomicU32::new(0);

/// Call the original through `slot`.
///
/// # Safety
/// `slot` must hold the trampoline of a function with the [`Native`] register signature.
unsafe fn original(slot: &TrampolineSlot, a: usize, b: usize, c: usize, d: usize) -> usize {
    let original: Native = unsafe { core::mem::transmute(slot.get()) };
    unsafe { original(a, b, c, d) }
}

/// Run plugin code on a game thread; a panic must never unwind into the game.
fn guarded(f: impl FnOnce(&PluginHost)) {
    if let Some(host) = HOST.get() {
        let _ = catch_unwind(AssertUnwindSafe(|| f(host)));
    }
}

/// `ShowOnWidget(widget, const FText& text, int32 id)`. A direct line is spoken now; a
/// cutscene line waits for its section's progress update.
unsafe extern "system" fn funnel_detour(widget: usize, text: usize, id: usize, r9: usize) -> usize {
    guarded(|host| {
        let id = id as i32;
        let Some(line) = read_ftext(host, text).filter(|line| !line.trim().is_empty()) else {
            host.log(
                LogLevel::Debug,
                &format!("Dispatch: subtitle id {id} had no readable text"),
            );
            return;
        };
        let line = line.trim();
        if DIRECT.get() || !CONFIRMING.load(Ordering::Acquire) {
            host.emit_subtitle(line, 1.0);
        } else if let Some((swept, text)) = CUTSCENE.shown(id, line.to_owned()) {
            host.log(
                LogLevel::Debug,
                &format!(
                    "Dispatch: cutscene subtitle id {swept} never confirmed, not spoken: {text}"
                ),
            );
        }
    });
    unsafe { original(&FUNNEL, widget, text, id, r9) }
}

/// `int32 USubtitleManager::AddSubtitle(FText)`: marks its `ShowOnWidget` as direct.
unsafe extern "system" fn add_detour(manager: usize, text: usize, r8: usize, r9: usize) -> usize {
    let outer = DIRECT.replace(true);
    let id = unsafe { original(&ADD, manager, text, r8, r9) };
    DIRECT.set(outer);
    id
}

/// `UpdateOnWidget(widget, int32 id, float elapsed, float duration)`: the section still
/// holds `id` after its shows ran, so that line is on screen.
unsafe extern "system" fn progress_detour(
    widget: usize,
    id: usize,
    elapsed: f32,
    duration: f32,
) -> usize {
    guarded(|host| {
        if let Some(line) = CUTSCENE.progressed(id as i32) {
            host.emit_subtitle(&line, 1.0);
        }
    });
    let original: Progress = unsafe { core::mem::transmute(PROGRESS.get()) };
    unsafe { original(widget, id, elapsed, duration) }
}

/// Voice-meter helper constructor: a card is about to appear.
unsafe extern "system" fn card_start_detour(
    this: usize,
    rdx: usize,
    r8: usize,
    r9: usize,
) -> usize {
    CARD.arm();
    unsafe { original(&CARD_START, this, rdx, r8, r9) }
}

/// `execCheckInitialized(UObject* context, FFrame& stack, void* result)`.
unsafe extern "system" fn card_text_detour(
    context: usize,
    stack: usize,
    result: usize,
    r9: usize,
) -> usize {
    if CARD.is_armed() {
        guarded(|host| {
            let line = read_local_fstring(host, stack, CARD_TEXT_LOCAL)
                .filter(|raw| is_plausible_text(raw))
                .and_then(|raw| card_line(&raw));
            if let Some(line) = line {
                if CARD.take() {
                    host.emit_subtitle(&line, 1.0);
                }
            }
        });
    }
    unsafe { original(&CARD_TEXT, context, stack, result, r9) }
}

/// Why the card source is not installed.
enum CardFailure {
    /// Reflection may still succeed once the engine has booted further: retry.
    NotYet(HookError),
    /// Neither reflection nor this build's addresses work.
    Unsupported(HookError),
}

pub(super) fn install() -> Result<(), HookError> {
    let host = HOST
        .get()
        .ok_or_else(|| HookError::other("host services not initialized"))?;
    let module = host
        .module_base(MODULE)
        .ok_or_else(|| HookError::not_found(format!("{MODULE} module not loaded")))?;

    let funnel = install_funnel(host, module);
    let card = install_card(host, module);
    match (funnel, card) {
        (Ok(()), Ok(())) => Ok(()),
        (_, Err(CardFailure::NotYet(error))) => Err(error),
        (Ok(()), Err(CardFailure::Unsupported(error))) => {
            host.warn(&format!("Dispatch: portrait cards disabled: {error}"));
            Ok(())
        }
        (Err(error), Ok(())) => {
            host.warn(&format!("Dispatch: centre subtitles disabled: {error}"));
            Ok(())
        }
        (Err(funnel), Err(CardFailure::Unsupported(card))) => Err(HookError::not_found(format!(
            "Dispatch: no subtitle source: {funnel}; {card}"
        ))),
    }
}

/// Centre subtitles. The confirmation hooks go in before the funnel so no line is shown
/// before its source can be told apart. Cutscene lines wait for confirmation only when both
/// are in: with `AddSubtitle` missing, direct lines would wait for a progress event that
/// never comes; with the progress event missing, cutscene lines would. Either failure
/// falls back to speaking every shown line, where sweeps may repeat (a warning).
fn install_funnel(host: &PluginHost, module: usize) -> Result<(), HookError> {
    if FUNNEL.is_set() {
        return Ok(());
    }
    // Every hook is attempted (collect first): `all` alone would stop at the first failure.
    let confirming = [
        (
            "AddSubtitle",
            &ADD_SUBTITLE,
            add_detour as *const () as usize,
            &ADD,
        ),
        (
            "subtitle progress",
            &SUBTITLE_PROGRESS,
            progress_detour as *const () as usize,
            &PROGRESS,
        ),
    ]
    .into_iter()
    .map(|(label, site, hook, slot)| {
        if slot.is_set() {
            return true;
        }
        site.resolve(host, module)
            .and_then(|target| detour(host, module, label, target, hook, slot))
            .inspect_err(|error| {
                host.warn(&format!(
                    "Dispatch: {label} not hooked, cutscene lines spoken unconfirmed: {error}"
                ));
            })
            .is_ok()
    })
    .collect::<Vec<bool>>()
    .into_iter()
    .all(|ok| ok);
    CONFIRMING.store(confirming, Ordering::Release);
    let target = SUBTITLE_FUNNEL.resolve(host, module)?;
    detour(
        host,
        module,
        "subtitle funnel",
        target,
        funnel_detour as *const () as usize,
        &FUNNEL,
    )
}

fn install_card(host: &PluginHost, module: usize) -> Result<(), CardFailure> {
    if CARD_START.is_set() && CARD_TEXT.is_set() {
        return Ok(());
    }
    let attempt = CARD_ATTEMPTS.fetch_add(1, Ordering::AcqRel) + 1;
    let (start, text) = match reflected_card_sites(host, module) {
        Ok(sites) => sites,
        Err(error) if attempt < CARD_REFLECTION_ATTEMPTS => return Err(CardFailure::NotYet(error)),
        Err(error) => {
            host.warn(&format!(
                "Dispatch: card reflection failed ({error}); trying this build's addresses"
            ));
            pinned_card_sites(host, module).map_err(CardFailure::Unsupported)?
        }
    };
    // Text before start: an armed gate with no text hook would never disarm.
    let install = |label, target, hook, slot: &TrampolineSlot| {
        if slot.is_set() {
            return Ok(());
        }
        detour(host, module, label, target, hook, slot)
    };
    install(
        "card text",
        text,
        card_text_detour as *const () as usize,
        &CARD_TEXT,
    )
    .and_then(|()| {
        install(
            "card start",
            start,
            card_start_detour as *const () as usize,
            &CARD_START,
        )
    })
    .map_err(CardFailure::NotYet)
}

/// `(constructor, CheckInitialized thunk)` found by name.
fn reflected_card_sites(host: &PluginHost, module: usize) -> Result<(usize, usize), HookError> {
    let engine = Unreal4Engine::initialize(host, module)
        .ok_or_else(|| HookError::not_found("UE4 engine anchors not found yet"))?;
    let text = engine.native_function(CARD_CLASS, CARD_TEXT_FUNCTION)?;
    let start = constructor_body(host, engine.class_constructor(CARD_CLASS)?);
    Ok((start, text))
}

fn pinned_card_sites(host: &PluginHost, module: usize) -> Result<(usize, usize), HookError> {
    Ok((
        PINNED_CARD_START.resolve(host, module)?,
        PINNED_CARD_TEXT.resolve(host, module)?,
    ))
}

fn detour(
    host: &PluginHost,
    module: usize,
    label: &str,
    target: usize,
    hook: usize,
    slot: &TrampolineSlot,
) -> Result<(), HookError> {
    slot.set(host.install_detour(target, hook)?);
    host.info(&format!(
        "Dispatch: {label} hooked at {MODULE}+{:#x}",
        target - module
    ));
    Ok(())
}
