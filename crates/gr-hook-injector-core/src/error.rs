/// Why an injection attempt failed.
///
/// The [`InjectError::AccessDenied`] variant is split out because the host acts on it: it
/// means this injector is not privileged enough for the target, so the host retries the spawn
/// through the elevated (`runas`) path. Everything else is terminal for the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InjectError {
    /// `OpenProcess` was denied. The target is almost certainly running elevated (or is a
    /// protected process) while this injector is not.
    AccessDenied(String),
    /// Any other Win32 failure along the allocate → write → `CreateRemoteThread` path.
    Other(String),
}

impl InjectError {
    /// Convenience constructor for [`InjectError::Other`].
    pub fn other(message: impl Into<String>) -> Self {
        InjectError::Other(message.into())
    }
}

impl core::fmt::Display for InjectError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            InjectError::AccessDenied(m) | InjectError::Other(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for InjectError {}
