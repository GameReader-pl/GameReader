use gr_core::CaptureTarget;

/// Foreground windows in which a session's shortcuts should work.
///
/// Windows ties the scope to the captured game's process or display. Other
/// targets cannot see which window is in front of a portal source, so every
/// window is in scope there.
#[derive(Debug, Clone, Copy)]
pub struct ForegroundScope {
    #[cfg(windows)]
    inner: gr_os_windows::ForegroundScope,
}

impl ForegroundScope {
    /// Derives the scope from the session's capture target.
    #[must_use]
    pub fn for_target(target: &CaptureTarget) -> Self {
        #[cfg(windows)]
        {
            Self {
                inner: gr_os_windows::ForegroundScope::for_target(target),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = target;
            Self {}
        }
    }

    /// Whether every foreground window is in scope, so there is nothing to watch.
    #[must_use]
    pub fn is_anywhere(&self) -> bool {
        #[cfg(windows)]
        {
            self.inner.is_anywhere()
        }
        #[cfg(not(windows))]
        {
            true
        }
    }

    /// Whether the current foreground window is in scope, or `None` when the
    /// system reports no foreground window.
    #[must_use]
    pub fn covers_foreground(&self) -> Option<bool> {
        #[cfg(windows)]
        {
            self.inner.covers_foreground()
        }
        #[cfg(not(windows))]
        {
            Some(true)
        }
    }
}
