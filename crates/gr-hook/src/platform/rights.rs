//! The rights GameReader and the game run with, side by side.
//!
//! A mismatch is the usual reason an injected runtime cannot call back, so it decides who the
//! pipe is opened to and is recorded for every session.

use gr_core::SessionError;

use super::{elevation, token};

/// What could be read about both processes; `None` means the token was not readable.
pub(super) struct Rights {
    pub(super) host_elevated: Option<bool>,
    pub(super) game_elevated: Option<bool>,
    host_sid: Option<String>,
    game_sid: Option<String>,
}

impl Rights {
    /// Read the rights of this process and of the game `pid`.
    pub(super) fn of(pid: u32) -> Self {
        let host = std::process::id();
        Self {
            host_elevated: elevation::process_elevation(host),
            game_elevated: elevation::process_elevation(pid),
            host_sid: token::user_sid(host)
                .inspect_err(|error| tracing::warn!(%error, "could not read our own account"))
                .ok(),
            // Expected for a protected game; `client_sid` falls back to our account.
            game_sid: token::user_sid(pid)
                .inspect_err(
                    |error| tracing::debug!(pid, %error, "could not read the game's account"),
                )
                .ok(),
        }
    }

    /// The account the pipe must admit: the game's, or ours when a protected game does not let
    /// us read it, since both normally belong to the same person.
    pub(super) fn client_sid(&self) -> Result<&str, SessionError> {
        self.game_sid
            .as_deref()
            .or(self.host_sid.as_deref())
            .ok_or_else(|| {
                SessionError::Provider(
                    "could not read the Windows account of the game or of GameReader".to_owned(),
                )
            })
    }

    pub(super) fn same_account(&self) -> Option<bool> {
        Some(self.host_sid.as_ref()? == self.game_sid.as_ref()?)
    }

    /// Advice to append when a freshly injected runtime never connected. Given only when its
    /// log proves Windows refused it and GameReader is known to be the more privileged side;
    /// empty otherwise.
    pub(super) fn refusal_advice(&self, runtime_log: &str) -> &'static str {
        let refused = runtime_log.contains("(os error 5)");
        match (self.host_elevated, self.game_elevated) {
            (Some(true), Some(false)) if refused => {
                " — GameReader runs as administrator but the game does not; close GameReader, \
                 start it normally and try again"
            }
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Rights;

    fn rights(host_sid: Option<&str>, game_sid: Option<&str>) -> Rights {
        Rights {
            host_elevated: None,
            game_elevated: None,
            host_sid: host_sid.map(str::to_owned),
            game_sid: game_sid.map(str::to_owned),
        }
    }

    #[test]
    fn the_pipe_admits_the_games_account_before_ours() {
        let both = rights(Some("host"), Some("game"));
        assert_eq!(both.client_sid().expect("sid"), "game");
        assert_eq!(both.same_account(), Some(false));

        let protected_game = rights(Some("host"), None);
        assert_eq!(protected_game.client_sid().expect("sid"), "host");
        assert_eq!(protected_game.same_account(), None);

        assert!(rights(None, None).client_sid().is_err());
    }

    #[test]
    fn advice_needs_a_proven_refusal_and_a_confirmed_mismatch() {
        const REFUSED: &str = "could not connect yet: Access is denied. (os error 5); waiting";
        let with = |host_elevated, game_elevated| Rights {
            host_elevated,
            game_elevated,
            ..rights(None, None)
        };
        assert!(with(Some(true), Some(false))
            .refusal_advice(REFUSED)
            .contains("start it normally"));
        for log in ["", "could not connect yet: not found (os error 2); waiting"] {
            assert_eq!(with(Some(true), Some(false)).refusal_advice(log), "");
        }
        for (host, game) in [
            (Some(true), Some(true)),
            (Some(false), Some(false)),
            (Some(false), Some(true)),
            (Some(true), None),
        ] {
            assert_eq!(with(host, game).refusal_advice(REFUSED), "");
        }
    }
}
