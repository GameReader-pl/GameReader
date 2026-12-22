use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gr_core::{OverlayScene, PixelRect};

use crate::commands::OverlayCommand;
use crate::presenter::FailedRenderer;

/// The rendering side effects a queued command may request.
///
/// Implemented by the live winit loop and by test doubles. Everything that can
/// show a window or capture input is behind this seam so the lifecycle rules
/// (deadline, cancellation, generation) are exercised by the production code
/// path even without an actual GL context.
pub(crate) trait CommandEffects {
    /// Whether a window/renderer currently exists.
    fn renderer_present(&self) -> bool;
    /// Creates the window + GL + egui resources. This is the slow step that
    /// can outlive the caller's deadline.
    fn ensure_renderer(&mut self) -> Result<(), String>;
    /// Places and reveals the window with `scene`, then requests a repaint.
    fn apply_update(&mut self, placement: PixelRect, scene: OverlayScene) -> Result<(), String>;
    /// Hides an existing window without destroying it.
    fn hide(&mut self);
    /// Destroys the window, GL resources, retained scene, and any interactive
    /// input state.
    fn retire_renderer(&mut self);
    /// Enables/disables ROI-edit interactivity.
    fn set_interactive(&mut self, enabled: bool);
    /// Clears interactive state without destroying the renderer.
    fn reset_interactive(&mut self);
}

/// Serializes command validity against the renderer lifecycle.
///
/// A command may be delivered long after its caller timed out or after a
/// session stop/new session. The renderer thread must therefore validate it
/// twice: once before any side effect and once after the potentially slow
/// renderer setup. This type owns only that decision; the actual window work
/// lives behind [`CommandEffects`].
pub(crate) struct CommandProcessor {
    applied_generation: u64,
    generation_source: std::sync::Arc<AtomicU64>,
    /// Set on the renderer thread as soon as a frame/context failure is
    /// detected. Commands that were already queued at that moment must not
    /// rebuild or reveal the failed window.
    failed_renderer: std::sync::Arc<Mutex<Option<FailedRenderer>>>,
}

impl CommandProcessor {
    #[cfg(test)]
    pub(crate) fn new(generation_source: std::sync::Arc<AtomicU64>) -> Self {
        let applied_generation = generation_source.load(Ordering::Acquire);
        Self::with_applied(
            generation_source,
            applied_generation,
            Arc::new(Mutex::new(None)),
        )
    }

    /// Resumes from an already-applied generation. The renderer thread calls
    /// this for every drained command so a generation that moved while the
    /// loop was parked is treated as a boundary exactly once.
    pub(crate) fn with_applied(
        generation_source: std::sync::Arc<AtomicU64>,
        applied_generation: u64,
        failed_renderer: Arc<Mutex<Option<FailedRenderer>>>,
    ) -> Self {
        Self {
            applied_generation,
            generation_source,
            failed_renderer,
        }
    }

    /// The generation currently applied by the renderer thread. Async render
    /// failures are reported against this value.
    pub(crate) fn applied_generation(&self) -> u64 {
        self.applied_generation
    }

    /// Applies `command` if it is still valid for the current renderer
    /// lifecycle, or returns the reason it was discarded.
    ///
    /// `clock` is injected so tests can model a deadline elapsing while the
    /// (slow) renderer setup runs, without sleeping.
    pub(crate) fn process(
        &mut self,
        generation: u64,
        deadline: Instant,
        cancelled: &AtomicBool,
        command: OverlayCommand,
        effects: &mut impl CommandEffects,
        clock: &dyn Fn() -> Instant,
    ) -> Result<(), String> {
        let source_generation = self.generation_source.load(Ordering::Acquire);

        // A newer generation starts a new renderer lifecycle. Retire whatever
        // the previous one left behind *before* the new command can run. This
        // is the ordering that makes a stale in-progress Update harmless even
        // when its own post-setup check has not run yet.
        if generation > self.applied_generation {
            effects.retire_renderer();
            effects.reset_interactive();
            self.applied_generation = generation;
        }

        // Hide is the one command that is always safe: its only possible
        // effect is to reduce exposure. Honour it after a deadline too, so a
        // timed-out hide can never leave a stale overlay on screen.
        if matches!(command, OverlayCommand::Hide) {
            effects.hide();
            return Ok(());
        }

        // Close is fail-safe only for the generation that still owns the
        // renderer. A Close from a retired generation must never destroy a
        // newer session's window.
        if matches!(command, OverlayCommand::Close) {
            if generation != self.applied_generation || generation != source_generation {
                return Err(stale_generation(generation, self.applied_generation));
            }
            effects.retire_renderer();
            return Ok(());
        }

        if generation != self.applied_generation {
            return Err(stale_generation(generation, self.applied_generation));
        }
        if generation != source_generation {
            return Err(format!(
                "discarding stale overlay {} command for generation {generation}; the renderer \
                 lifecycle already moved to generation {source_generation}",
                command.label()
            ));
        }
        if self.renderer_failed(generation) {
            return Err(failed_error(generation));
        }
        if expired(deadline, cancelled, clock) {
            return Err(expired_error(command.label()));
        }

        match command {
            OverlayCommand::Prepare => {
                let existed = effects.renderer_present();
                effects.ensure_renderer()?;
                if let Err(error) =
                    self.validate_after_setup(generation, deadline, cancelled, clock)
                {
                    if !existed {
                        effects.retire_renderer();
                    }
                    return Err(error);
                }
                Ok(())
            }
            OverlayCommand::Update { placement, scene } => {
                let existed = effects.renderer_present();
                effects.ensure_renderer()?;
                if let Err(error) =
                    self.validate_after_setup(generation, deadline, cancelled, clock)
                {
                    // The caller already received a timeout (or the session
                    // moved on), so a renderer created by this command must not
                    // stay resident or become visible.
                    if !existed {
                        effects.retire_renderer();
                    }
                    return Err(error);
                }
                effects.apply_update(placement, scene)
            }
            OverlayCommand::SetInteractive(enabled) => {
                effects.set_interactive(enabled);
                Ok(())
            }
            OverlayCommand::Hide | OverlayCommand::Close => {
                unreachable!("handled before the validity checks")
            }
        }
    }

    fn validate_after_setup(
        &self,
        generation: u64,
        deadline: Instant,
        cancelled: &AtomicBool,
        clock: &dyn Fn() -> Instant,
    ) -> Result<(), String> {
        let source_generation = self.generation_source.load(Ordering::Acquire);
        if generation != source_generation {
            return Err(format!(
                "discarding overlay command for generation {generation} after renderer setup; \
                 the lifecycle moved to generation {source_generation}"
            ));
        }
        if self.renderer_failed(generation) {
            return Err(failed_error(generation));
        }
        if expired(deadline, cancelled, clock) {
            return Err("overlay command expired while creating the renderer".to_owned());
        }
        Ok(())
    }

    fn renderer_failed(&self, generation: u64) -> bool {
        self.failed_renderer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|failed| failed.generation == generation)
    }
}

fn expired(deadline: Instant, cancelled: &AtomicBool, clock: &dyn Fn() -> Instant) -> bool {
    cancelled.load(Ordering::Acquire) || clock() >= deadline
}

fn stale_generation(generation: u64, applied: u64) -> String {
    format!(
        "discarding stale overlay command for generation {generation}; the renderer lifecycle \
         already applied generation {applied}"
    )
}

fn expired_error(command: &str) -> String {
    format!("discarding expired overlay {command} command: the caller already received a timeout")
}

fn failed_error(generation: u64) -> String {
    format!(
        "discarding overlay command for generation {generation}: the renderer already failed and \
         needs a new lifecycle generation"
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use crossbeam_channel::unbounded;
    use gr_core::{OverlayError, OverlayPresenter as _, OverlayScene, PixelRect};

    use super::*;
    use crate::commands::{CommandEnvelope, OverlayCommand};
    use crate::presenter::EguiOverlayPresenter;
    use crate::window::Waker;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Effect {
        Ensure,
        ApplyUpdate,
        Hide,
        Retire,
        SetInteractive(bool),
        ResetInteractive,
    }

    struct FakeEffects {
        renderer: bool,
        events: Vec<Effect>,
        interactive: bool,
        ensure_error: Option<String>,
        clock: Rc<Cell<Instant>>,
        setup_cost: Duration,
    }

    impl FakeEffects {
        fn new(clock: Rc<Cell<Instant>>) -> Self {
            Self {
                renderer: false,
                events: Vec::new(),
                interactive: false,
                ensure_error: None,
                clock,
                setup_cost: Duration::ZERO,
            }
        }

        fn with_slow_setup(mut self, cost: Duration) -> Self {
            self.setup_cost = cost;
            self
        }
    }

    impl CommandEffects for FakeEffects {
        fn renderer_present(&self) -> bool {
            self.renderer
        }

        fn ensure_renderer(&mut self) -> Result<(), String> {
            self.events.push(Effect::Ensure);
            self.clock.set(self.clock.get() + self.setup_cost);
            if let Some(error) = &self.ensure_error {
                return Err(error.clone());
            }
            self.renderer = true;
            Ok(())
        }

        fn apply_update(
            &mut self,
            _placement: PixelRect,
            _scene: OverlayScene,
        ) -> Result<(), String> {
            self.events.push(Effect::ApplyUpdate);
            Ok(())
        }

        fn hide(&mut self) {
            self.events.push(Effect::Hide);
        }

        fn retire_renderer(&mut self) {
            self.events.push(Effect::Retire);
            self.renderer = false;
            self.interactive = false;
        }

        fn set_interactive(&mut self, enabled: bool) {
            self.events.push(Effect::SetInteractive(enabled));
            self.interactive = enabled;
        }

        fn reset_interactive(&mut self) {
            self.events.push(Effect::ResetInteractive);
            self.interactive = false;
        }
    }

    struct Harness {
        processor: CommandProcessor,
        source: Arc<AtomicU64>,
        clock: Rc<Cell<Instant>>,
    }

    impl Harness {
        fn new(generation: u64) -> Self {
            let clock = Rc::new(Cell::new(Instant::now()));
            let source = Arc::new(AtomicU64::new(generation));
            Self {
                processor: CommandProcessor::new(Arc::clone(&source)),
                source,
                clock,
            }
        }

        fn effects(&self) -> FakeEffects {
            FakeEffects::new(Rc::clone(&self.clock))
        }

        fn process(
            &mut self,
            effects: &mut FakeEffects,
            generation: u64,
            deadline: Instant,
            cancelled: &AtomicBool,
            command: OverlayCommand,
        ) -> Result<(), String> {
            let clock = Rc::clone(&self.clock);
            self.processor.process(
                generation,
                deadline,
                cancelled,
                command,
                effects,
                &move || clock.get(),
            )
        }
    }

    fn update() -> OverlayCommand {
        OverlayCommand::Update {
            placement: PixelRect {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            },
            scene: OverlayScene {
                branding: None,
                rois: Vec::new(),
                target_width: 10,
                target_height: 10,
                volume: None,
            },
        }
    }

    fn fresh() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn a_queued_update_past_its_deadline_never_touches_the_renderer() {
        let mut harness = Harness::new(1);
        let mut effects = harness.effects();
        let now = harness.clock.get();
        let cancelled = fresh();

        let result = harness.process(
            &mut effects,
            1,
            now - Duration::from_millis(1),
            &cancelled,
            update(),
        );

        assert!(result.is_err());
        assert!(effects.events.is_empty());
        assert!(!effects.events.contains(&Effect::Ensure));
        assert!(!effects.events.contains(&Effect::ApplyUpdate));
        assert!(!effects.renderer);
    }

    #[test]
    fn a_setup_that_outlives_the_deadline_retires_the_late_renderer() {
        let mut harness = Harness::new(1);
        let mut effects = harness.effects().with_slow_setup(Duration::from_millis(50));
        let now = harness.clock.get();
        let cancelled = fresh();

        let result = harness.process(
            &mut effects,
            1,
            now + Duration::from_millis(10),
            &cancelled,
            update(),
        );

        assert!(result.is_err(), "setup past the deadline must fail");
        assert_eq!(effects.events, vec![Effect::Ensure, Effect::Retire]);
        assert!(
            !effects.events.contains(&Effect::ApplyUpdate),
            "a timed-out setup must never reveal the window"
        );
        assert!(!effects.renderer);
    }

    #[test]
    fn a_cancelled_command_is_never_applied_even_before_its_deadline() {
        let mut harness = Harness::new(1);
        let mut effects = harness.effects();
        let now = harness.clock.get();
        let cancelled = AtomicBool::new(true);

        let result = harness.process(
            &mut effects,
            1,
            now + Duration::from_secs(60),
            &cancelled,
            OverlayCommand::SetInteractive(true),
        );

        assert!(result.is_err());
        assert!(!effects.interactive);
        assert!(!effects.events.contains(&Effect::SetInteractive(true)));
    }

    #[test]
    fn a_command_enqueued_before_a_render_failure_cannot_rebuild_that_generation() {
        let harness = Harness::new(1);
        let failed = Arc::new(Mutex::new(Some(crate::presenter::FailedRenderer {
            generation: 1,
            reason: "the overlay frame could not be presented: swap failed".to_owned(),
        })));
        let mut processor =
            CommandProcessor::with_applied(Arc::clone(&harness.source), 1, Arc::clone(&failed));
        let mut effects = harness.effects();
        let cancelled = fresh();
        let clock = Rc::clone(&harness.clock);
        let now = clock.get();

        let result = processor.process(
            1,
            now + Duration::from_secs(60),
            &cancelled,
            update(),
            &mut effects,
            &move || clock.get(),
        );

        assert!(result.is_err());
        assert!(!effects.events.contains(&Effect::Ensure));
        assert!(!effects.events.contains(&Effect::ApplyUpdate));
        assert!(!effects.renderer);
    }

    #[test]
    fn expired_hide_and_close_are_still_honoured() {
        let mut harness = Harness::new(1);
        let now = harness.clock.get();
        let cancelled = fresh();

        let mut hide_effects = harness.effects();
        harness
            .process(
                &mut hide_effects,
                1,
                now - Duration::from_millis(1),
                &cancelled,
                OverlayCommand::Hide,
            )
            .expect("hide is fail-safe after its deadline");
        assert!(hide_effects.events.contains(&Effect::Hide));

        let mut close_effects = harness.effects();
        harness
            .process(
                &mut close_effects,
                1,
                now - Duration::from_millis(1),
                &cancelled,
                OverlayCommand::Close,
            )
            .expect("close is fail-safe after its deadline");
        assert!(close_effects.events.contains(&Effect::Retire));
    }

    #[test]
    fn a_new_session_generation_retires_the_old_window_and_ignores_stale_input() {
        let mut harness = Harness::new(1);
        let now = harness.clock.get();
        let cancelled = fresh();
        let mut effects = harness.effects();
        effects.renderer = true;

        harness.source.store(2, Ordering::Release);
        harness
            .process(
                &mut effects,
                2,
                now + Duration::from_secs(60),
                &cancelled,
                update(),
            )
            .expect("new generation update");

        assert_eq!(effects.events[0], Effect::Retire);
        assert!(effects.events.contains(&Effect::ApplyUpdate));
        assert_eq!(harness.processor.applied_generation(), 2);

        let stale = harness.process(
            &mut effects,
            1,
            now + Duration::from_secs(60),
            &cancelled,
            OverlayCommand::SetInteractive(true),
        );
        assert!(stale.is_err());
        assert!(!effects.interactive);
    }

    #[test]
    fn a_stale_close_cannot_destroy_a_newer_session_window() {
        let mut harness = Harness::new(1);
        let now = harness.clock.get();
        let cancelled = fresh();
        let mut effects = harness.effects();

        harness.source.store(2, Ordering::Release);
        harness
            .process(
                &mut effects,
                2,
                now + Duration::from_secs(60),
                &cancelled,
                update(),
            )
            .expect("new generation update");
        effects.events.clear();

        let result = harness.process(
            &mut effects,
            1,
            now + Duration::from_secs(60),
            &cancelled,
            OverlayCommand::Close,
        );

        assert!(result.is_err());
        assert!(
            effects.renderer,
            "a stale Close must not drop the new window"
        );
        assert!(!effects.events.contains(&Effect::Retire));
    }

    #[test]
    fn a_timed_out_update_then_close_never_shows_or_enables_input() {
        let mut harness = Harness::new(1);
        let now = harness.clock.get();
        let cancelled = AtomicBool::new(true);
        let mut effects = harness.effects();

        assert!(harness
            .process(
                &mut effects,
                1,
                now + Duration::from_secs(60),
                &cancelled,
                OverlayCommand::SetInteractive(true),
            )
            .is_err());
        assert!(harness
            .process(
                &mut effects,
                1,
                now + Duration::from_secs(60),
                &cancelled,
                update(),
            )
            .is_err());
        harness
            .process(
                &mut effects,
                1,
                now + Duration::from_secs(60),
                &cancelled,
                OverlayCommand::Close,
            )
            .expect("close remains valid");

        assert!(!effects.events.contains(&Effect::ApplyUpdate));
        assert!(!effects.interactive);
        assert!(!effects.renderer);
    }

    #[test]
    fn an_expired_prepare_does_not_create_a_window() {
        let mut harness = Harness::new(1);
        let now = harness.clock.get();
        let cancelled = fresh();
        let mut effects = harness.effects();

        let result = harness.process(
            &mut effects,
            1,
            now - Duration::from_millis(1),
            &cancelled,
            OverlayCommand::Prepare,
        );

        assert!(result.is_err());
        assert!(!effects.events.contains(&Effect::Ensure));
        assert!(!effects.renderer);
    }

    /// End-to-end through the real presenter transport: the presenter times
    /// out, marks the envelope cancelled, and the production command processor
    /// then refuses to show it even though it is still queued.
    #[test]
    fn presenter_timeout_cancels_the_envelope_before_the_processor_runs_it() {
        let (cmd_tx, cmd_rx) = unbounded();
        let generation = Arc::new(AtomicU64::new(1));
        let presenter = EguiOverlayPresenter {
            cmd_tx,
            waker: Waker::default(),
            generation: Arc::clone(&generation),
            failed_renderer: Arc::new(Mutex::new(None)),
            command_timeout: Duration::from_millis(20),
        };

        let error = presenter
            .update(
                PixelRect {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10,
                },
                &OverlayScene {
                    branding: None,
                    rois: Vec::new(),
                    target_width: 10,
                    target_height: 10,
                    volume: None,
                },
            )
            .expect_err("the fake transport never acknowledges");
        assert!(matches!(error, OverlayError::Presenter(reason) if reason.contains("acknowledge")));

        let CommandEnvelope {
            command,
            generation,
            deadline,
            cancelled,
            reply: _,
        } = cmd_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("command was enqueued");
        assert!(cancelled.load(Ordering::Acquire));

        let clock = Rc::new(Cell::new(Instant::now()));
        let mut processor = CommandProcessor::new(Arc::new(AtomicU64::new(1)));
        let mut effects = FakeEffects::new(Rc::clone(&clock));
        let result = processor.process(
            generation,
            deadline,
            &cancelled,
            command,
            &mut effects,
            &move || clock.get(),
        );

        assert!(result.is_err());
        assert!(!effects.events.contains(&Effect::Ensure));
        assert!(!effects.events.contains(&Effect::ApplyUpdate));
    }
}
