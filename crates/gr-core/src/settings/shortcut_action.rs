use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use specta::Type;

/// Closed enum of every shortcut the app binds. Adding a new shortcut means
/// adding a variant here and a default accelerator in [`Self::default_accelerator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub enum ShortcutAction {
    /// Raise the audio volume by one step.
    VolumeUp,
    /// Lower the audio volume by one step.
    VolumeDown,
    /// Show / hide the overlay window.
    ToggleOverlay,
    /// Raise the base playback speed by one step.
    SpeedUp,
    /// Lower the base playback speed by one step.
    SpeedDown,
    /// Toggle the overlay's interactive ROI-edit mode (drag ROI corners
    /// over the game). OCR sessions only.
    ToggleRoiEditMode,
    /// Stop an active session, then show session setup; when idle, only show setup.
    ShowSession,
    /// Skip the current clip without ending the session or clearing queued clips.
    Skip,
}

impl ShortcutAction {
    /// Lowercase identifier persisted in the settings JSON.
    pub const fn as_str(&self) -> &'static str {
        match self {
            ShortcutAction::VolumeUp => "volume_up",
            ShortcutAction::VolumeDown => "volume_down",
            ShortcutAction::ToggleOverlay => "toggle_overlay",
            ShortcutAction::SpeedUp => "speed_up",
            ShortcutAction::SpeedDown => "speed_down",
            ShortcutAction::ToggleRoiEditMode => "toggle_roi_edit_mode",
            ShortcutAction::ShowSession => "show_session",
            ShortcutAction::Skip => "skip",
        }
    }

    /// Human-readable label for the settings UI.
    pub const fn label(&self) -> &'static str {
        match self {
            ShortcutAction::VolumeUp => "Volume Up",
            ShortcutAction::VolumeDown => "Volume Down",
            ShortcutAction::ToggleOverlay => "Toggle Overlay",
            ShortcutAction::SpeedUp => "Speed Up",
            ShortcutAction::SpeedDown => "Speed Down",
            ShortcutAction::ToggleRoiEditMode => "Toggle ROI Edit Mode",
            ShortcutAction::ShowSession => "Show Session",
            ShortcutAction::Skip => "Skip",
        }
    }

    /// Default keyboard accelerator for first-launch users.
    pub const fn default_accelerator(&self) -> &'static str {
        match self {
            ShortcutAction::VolumeUp => "PageUp",
            ShortcutAction::VolumeDown => "PageDown",
            ShortcutAction::ToggleOverlay => "Alt+D",
            // "Plus" isn't a recognized key token in the global-hotkey crate's
            // accelerator parser (only "Equal"/"=" for the physical +/= key,
            // and "NumpadPlus" for the numpad) — registering "Ctrl+Plus"
            // silently failed at startup.
            ShortcutAction::SpeedUp => "Ctrl+Equal",
            ShortcutAction::SpeedDown => "Ctrl+Minus",
            ShortcutAction::ToggleRoiEditMode => "Ctrl+Alt+R",
            ShortcutAction::ShowSession => "Home",
            ShortcutAction::Skip => "End",
        }
    }

    /// Whether holding the key must fire the action only once. Volume and
    /// speed nudges repeat while held; the others are not idempotent, so
    /// OS key auto-repeat must not re-trigger them until release.
    pub const fn fires_once_per_press(&self) -> bool {
        matches!(self, ShortcutAction::ShowSession | ShortcutAction::Skip)
    }

    /// All variants — used by [`crate::ShortcutsSettings::ensure_all_actions`]
    /// to backfill missing defaults when new actions are added.
    pub const fn all() -> &'static [ShortcutAction] {
        &[
            ShortcutAction::VolumeUp,
            ShortcutAction::VolumeDown,
            ShortcutAction::ToggleOverlay,
            ShortcutAction::SpeedUp,
            ShortcutAction::SpeedDown,
            ShortcutAction::ToggleRoiEditMode,
            ShortcutAction::ShowSession,
            ShortcutAction::Skip,
        ]
    }
}

impl fmt::Display for ShortcutAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Returned by [`ShortcutAction::from_str`] when the input does not match
/// any variant's [`ShortcutAction::as_str`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutActionParseError(pub String);

impl fmt::Display for ShortcutActionParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown shortcut action `{}`", self.0)
    }
}

impl std::error::Error for ShortcutActionParseError {}

impl FromStr for ShortcutAction {
    type Err = ShortcutActionParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        for action in Self::all() {
            if action.as_str() == s {
                return Ok(*action);
            }
        }
        Err(ShortcutActionParseError(s.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_str_covers_all_variants() {
        assert_eq!(ShortcutAction::VolumeUp.as_str(), "volume_up");
        assert_eq!(ShortcutAction::VolumeDown.as_str(), "volume_down");
        assert_eq!(ShortcutAction::ToggleOverlay.as_str(), "toggle_overlay");
        assert_eq!(ShortcutAction::SpeedUp.as_str(), "speed_up");
        assert_eq!(ShortcutAction::SpeedDown.as_str(), "speed_down");
        assert_eq!(
            ShortcutAction::ToggleRoiEditMode.as_str(),
            "toggle_roi_edit_mode"
        );
    }

    #[test]
    fn label_covers_all_variants() {
        assert_eq!(ShortcutAction::VolumeUp.label(), "Volume Up");
        assert_eq!(ShortcutAction::VolumeDown.label(), "Volume Down");
        assert_eq!(ShortcutAction::ToggleOverlay.label(), "Toggle Overlay");
        assert_eq!(ShortcutAction::SpeedUp.label(), "Speed Up");
        assert_eq!(ShortcutAction::SpeedDown.label(), "Speed Down");
        assert_eq!(
            ShortcutAction::ToggleRoiEditMode.label(),
            "Toggle ROI Edit Mode"
        );
    }

    #[test]
    fn default_accelerator_covers_all_variants() {
        assert_eq!(ShortcutAction::VolumeUp.default_accelerator(), "PageUp");
        assert_eq!(ShortcutAction::VolumeDown.default_accelerator(), "PageDown");
        assert_eq!(ShortcutAction::ToggleOverlay.default_accelerator(), "Alt+D");
        assert_eq!(ShortcutAction::SpeedUp.default_accelerator(), "Ctrl+Equal");
        assert_eq!(
            ShortcutAction::SpeedDown.default_accelerator(),
            "Ctrl+Minus"
        );
        assert_eq!(
            ShortcutAction::ToggleRoiEditMode.default_accelerator(),
            "Ctrl+Alt+R"
        );
    }

    #[test]
    fn all_lists_every_variant() {
        let all = ShortcutAction::all();
        assert!(all.contains(&ShortcutAction::VolumeUp));
        assert!(all.contains(&ShortcutAction::VolumeDown));
        assert!(all.contains(&ShortcutAction::ToggleOverlay));
        assert!(all.contains(&ShortcutAction::SpeedUp));
        assert!(all.contains(&ShortcutAction::SpeedDown));
        assert!(all.contains(&ShortcutAction::ToggleRoiEditMode));
    }

    #[test]
    fn from_str_round_trip() {
        for action in ShortcutAction::all() {
            let parsed: ShortcutAction = action.as_str().parse().expect("round-trip");
            assert_eq!(*action, parsed);
        }
    }

    #[test]
    fn from_str_rejects_unknown() {
        let err = "nope".parse::<ShortcutAction>().unwrap_err();
        assert_eq!(err.0, "nope");
    }
}
