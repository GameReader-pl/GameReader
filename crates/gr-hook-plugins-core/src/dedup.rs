use std::sync::Mutex;

/// Suppresses consecutive duplicate subtitles. Many games re-fire the same text every
/// frame while a line is on screen; a plugin runs each detected string through
/// [`Dedup::accept`] and only emits when it returns `true`.
///
/// Uses a `Mutex` (not `RefCell`) so it is `Sync` and can live in a `static` alongside a
/// stashed [`crate::PluginHost`] for use from detour callbacks.
#[derive(Debug, Default)]
pub struct Dedup {
    last: Mutex<Option<String>>,
}

impl Dedup {
    /// `const` so a plugin can hold it in a `static` for use from detour callbacks.
    pub const fn new() -> Self {
        Self {
            last: Mutex::new(None),
        }
    }

    /// Returns `true` (recording `text`) if it differs from the previously accepted value;
    /// `false` if it's a repeat.
    pub fn accept(&self, text: &str) -> bool {
        let mut last = self.last.lock().expect("dedup mutex poisoned");
        if last.as_deref() == Some(text) {
            false
        } else {
            *last = Some(text.to_owned());
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Dedup;

    #[test]
    fn suppresses_consecutive_duplicates() {
        let dedup = Dedup::new();
        assert!(dedup.accept("a"));
        assert!(!dedup.accept("a"));
        assert!(dedup.accept("b"));
        assert!(dedup.accept("a")); // changed again -> accepted
    }
}
