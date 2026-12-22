use serde::{Deserialize, Serialize};
use specta::Type;

/// Cross-cutting application toggles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct SystemSettings {
    /// Whether the app looks for updates on its own. It only ever checks:
    /// downloading and installing always wait for the user. The `alias` keeps
    /// the choice saved under the pre-rename name.
    #[serde(alias = "automatic_updates")]
    pub check_updates_automatically: bool,
    /// Whether closing the main window minimizes to the system tray.
    pub minimize_to_tray: bool,
    /// Destroy the main window when a session starts so only the overlay (if
    /// enabled) remains visible. The tray's "Pokaż okno" entry recreates the
    /// window on demand. Tray menu is always accessible.
    /// The `alias` carries over blobs written under the pre-rename name, so a
    /// user who turned this off keeps it off instead of silently healing back
    /// to the `true` default.
    #[serde(
        default = "default_destroy_window_on_session_start",
        alias = "hide_window_on_session_start"
    )]
    pub destroy_window_on_session_start: bool,
    /// Global UI scale factor. 100 means 1:1 scaling; smaller values shrink the
    /// interface, larger values magnify it. Kept within a safe range so the
    /// app stays usable and does not break layout assumptions.
    #[serde(default = "default_ui_scale_percent")]
    pub ui_scale_percent: u8,
    /// Whether an OCR session should stay silent when the pack entry that was
    /// part of the most recently spoken group reappears after a disappearance
    /// (for example after returning from the game's main menu).
    ///
    /// The existing line-lifetime playback history already suppresses a
    /// re-reading while the tracked visual line stays on screen. This field
    /// adds the cross-occurrence memory: once the line has disappeared and is
    /// resolved again, an entry from the most recent spoken group is not played
    /// a second time. A genuinely different pack entry still plays. Defaults to
    /// `true`, including for settings blobs written before this field existed,
    /// so an upgraded install gets the anti-replay behaviour without a database
    /// migration.
    #[serde(default = "default_suppress_last_subtitle_replay")]
    pub suppress_last_subtitle_replay: bool,
}

fn default_destroy_window_on_session_start() -> bool {
    true
}

fn default_ui_scale_percent() -> u8 {
    100
}

fn default_suppress_last_subtitle_replay() -> bool {
    true
}

/// Minimum UI scale percentage. Below this the text becomes unreadable.
pub const UI_SCALE_PERCENT_MIN: u8 = 75;
/// Maximum UI scale percentage. Above this the layout starts to overflow.
pub const UI_SCALE_PERCENT_MAX: u8 = 150;

impl Default for SystemSettings {
    fn default() -> Self {
        Self {
            check_updates_automatically: true,
            minimize_to_tray: true,
            destroy_window_on_session_start: default_destroy_window_on_session_start(),
            ui_scale_percent: default_ui_scale_percent(),
            suppress_last_subtitle_replay: default_suppress_last_subtitle_replay(),
        }
    }
}

impl SystemSettings {
    /// Validates the UI scale range. Every other field is a plain bool and
    /// needs no validation.
    pub fn validate(&self) -> Result<(), crate::settings::error::SettingsError> {
        if self.ui_scale_percent < UI_SCALE_PERCENT_MIN
            || self.ui_scale_percent > UI_SCALE_PERCENT_MAX
        {
            return Err(crate::settings::error::SettingsError::Constraint(format!(
                "ui_scale_percent must be between {UI_SCALE_PERCENT_MIN} and {UI_SCALE_PERCENT_MAX}"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_rename_json_keeps_an_opted_out_window_setting() {
        let legacy = r#"{
            "automatic_updates": true,
            "minimize_to_tray": false,
            "hide_window_on_session_start": false
        }"#;
        let s: SystemSettings = serde_json::from_str(legacy).expect("legacy json");
        assert!(!s.destroy_window_on_session_start);
    }

    #[test]
    fn pre_rename_json_keeps_opted_out_update_checks() {
        let legacy = r#"{
            "automatic_updates": false,
            "minimize_to_tray": true
        }"#;
        let s: SystemSettings = serde_json::from_str(legacy).expect("legacy json");
        assert!(!s.check_updates_automatically);
    }

    #[test]
    fn legacy_json_defaults_replay_suppression_on() {
        // Settings blobs written before the field existed must not silently
        // opt an upgraded install out of the new anti-replay behaviour.
        let legacy = r#"{
            "automatic_updates": true,
            "minimize_to_tray": true,
            "destroy_window_on_session_start": true,
            "ui_scale_percent": 100
        }"#;
        let s: SystemSettings = serde_json::from_str(legacy).expect("legacy json");
        assert!(s.suppress_last_subtitle_replay);
    }

    #[test]
    fn serde_roundtrip() {
        let s = SystemSettings {
            check_updates_automatically: false,
            minimize_to_tray: true,
            destroy_window_on_session_start: false,
            ui_scale_percent: 120,
            suppress_last_subtitle_replay: false,
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: SystemSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        assert!(!back.suppress_last_subtitle_replay);
    }

    #[test]
    fn minimize_to_tray_defaults_to_true() {
        assert!(SystemSettings::default().minimize_to_tray);
    }

    #[test]
    fn replay_suppression_defaults_to_true() {
        assert!(SystemSettings::default().suppress_last_subtitle_replay);
    }
}
