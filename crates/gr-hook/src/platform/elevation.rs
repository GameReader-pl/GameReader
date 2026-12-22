//! Who is running as administrator: the game, and us.
//!
//! A process can only be injected into by something at least as privileged as it is, so when
//! the game is elevated and the app is not, the injector has to be launched through UAC (see
//! [`super::elevate`]). Both checks read the process token's `TokenElevation` field.

use std::os::windows::io::AsRawHandle;

use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION};

use super::token;

/// Whether the process `pid` runs elevated.
///
/// `false` when the token cannot be read at all (process gone, or too privileged to query).
/// A false negative is recoverable: the injector reports `ERROR_ACCESS_DENIED` distinctly and
/// the caller retries elevated.
pub fn is_process_elevated(pid: u32) -> bool {
    process_elevation(pid).unwrap_or(false)
}

/// Whether *this* process runs elevated. When it does, a plain spawn already has the rights
/// to inject into an elevated game and no UAC prompt is needed.
pub fn is_self_elevated() -> bool {
    is_process_elevated(std::process::id())
}

/// Like [`is_process_elevated`], but `None` when the token cannot be read, for diagnostics
/// that must not present a guess as a fact.
pub fn process_elevation(pid: u32) -> Option<bool> {
    let token = token::open(pid).ok()?;
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut size: u32 = 0;
    // SAFETY: the token is open for querying and the buffer is exactly one `TOKEN_ELEVATION`.
    let ok = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&raw mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    };
    (ok != 0).then_some(elevation.TokenIsElevated != 0)
}

#[cfg(test)]
mod tests {
    use super::{is_process_elevated, process_elevation};

    #[test]
    fn our_own_elevation_is_readable() {
        assert!(process_elevation(std::process::id()).is_some());
    }

    #[test]
    fn a_process_that_cannot_be_opened_is_not_elevated() {
        assert!(!is_process_elevated(0xFFFF_FFF0));
        assert_eq!(process_elevation(0xFFFF_FFF0), None);
    }
}
