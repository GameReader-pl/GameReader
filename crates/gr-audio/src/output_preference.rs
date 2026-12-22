use std::sync::{Arc, RwLock};

/// Live app-wide output selection shared by session audio and sound effects.
/// `None` follows the system default. Device availability never changes the
/// preference, so reconnecting a manually selected device restores it.
#[derive(Debug, Clone, Default)]
pub struct OutputPreference(Arc<RwLock<Option<String>>>);

impl OutputPreference {
    /// Creates a preference from persisted sound settings.
    pub fn new(id: Option<String>) -> Self {
        Self(Arc::new(RwLock::new(id)))
    }

    /// Updates all attached workers without blocking on device I/O.
    pub fn set(&self, id: Option<String>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = id;
    }

    /// Returns the current desired device ID, or system-default mode.
    pub fn get(&self) -> Option<String> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workers_share_live_selection_and_default_reset() {
        let preference = OutputPreference::new(Some("speakers".into()));
        let session = preference.clone();
        let sfx = preference.clone();
        preference.set(Some("headphones".into()));
        assert_eq!(session.get().as_deref(), Some("headphones"));
        assert_eq!(sfx.get(), session.get());
        preference.set(None);
        assert_eq!(session.get(), None);
        assert_eq!(sfx.get(), None);
    }
}
