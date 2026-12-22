use std::sync::atomic::{AtomicBool, Ordering};

/// Mirrors `SystemSettings::minimize_to_tray` for the window-event hook, which
/// is synchronous and so cannot await the database. `update_system_settings`
/// is the only writer.
#[derive(Debug, Default)]
pub struct MinimizeToTray(AtomicBool);

impl MinimizeToTray {
    pub fn new(initial: bool) -> Self {
        Self(AtomicBool::new(initial))
    }

    pub fn set(&self, minimize: bool) {
        self.0.store(minimize, Ordering::SeqCst);
    }

    pub fn get(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Whether a game session is running. Mirrors `SharedSession`, which lives
/// behind an async mutex the synchronous window-event hook cannot lock. Only
/// the session start/stop paths write it.
#[derive(Debug, Default)]
pub struct SessionActive(AtomicBool);

impl SessionActive {
    pub fn set_active(&self, active: bool) {
        self.0.store(active, Ordering::SeqCst);
    }

    pub fn is_active(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimize_to_tray_starts_at_the_given_initial_value() {
        assert!(MinimizeToTray::new(true).get());
        assert!(!MinimizeToTray::new(false).get());
    }

    #[test]
    fn minimize_to_tray_default_is_false() {
        assert!(!MinimizeToTray::default().get());
    }

    #[test]
    fn minimize_to_tray_set_overwrites_the_stored_value() {
        let flag = MinimizeToTray::new(false);
        flag.set(true);
        assert!(flag.get());
        flag.set(false);
        assert!(!flag.get());
    }

    #[test]
    fn session_active_default_is_false() {
        assert!(!SessionActive::default().is_active());
    }

    #[test]
    fn session_active_set_active_overwrites_the_stored_value() {
        let active = SessionActive::default();
        active.set_active(true);
        assert!(active.is_active());
        active.set_active(false);
        assert!(!active.is_active());
    }
}
