use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::SettingsError;

/// Where the overlay window lives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum OverlayMode {
    /// Transparent, always-on-top `WebviewWindow` owned by the app. Default.
    #[default]
    External,
    /// Reserved for a future in-process overlay adapter. Currently rejected
    /// by [`OverlaySettings::validate`] as no presenter implements it.
    Internal,
}

/// Per-session overlay window settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct OverlaySettings {
    /// Master switch — when `false`, the overlay window stays hidden.
    pub enabled: bool,
    /// Where the overlay window lives (external today; internal reserved).
    pub mode: OverlayMode,
    /// Render the "GameReader" branding label on the overlay.
    pub show_branding: bool,
    /// Draw ROI rectangles on the overlay (debug / wizard mode).
    pub show_rois: bool,
    /// Draw each ROI's enabled center-line filter bands as guides inside its
    /// rectangle. Only has an effect while `show_rois` is on, since the bands
    /// are drawn relative to the ROI box.
    #[serde(default = "default_true")]
    pub show_center_lines: bool,
    /// Show the transient volume OSD on volume changes.
    pub show_volume: bool,
}

fn default_true() -> bool {
    true
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: OverlayMode::External,
            show_branding: true,
            show_rois: true,
            show_center_lines: true,
            show_volume: true,
        }
    }
}

impl OverlaySettings {
    /// Rejects [`OverlayMode::Internal`] until that presenter ships.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.mode == OverlayMode::Internal {
            return Err(SettingsError::OverlayModeUnavailable);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_enable_external_overlay_content() {
        let settings = OverlaySettings::default();
        assert!(settings.enabled);
        assert_eq!(settings.mode, OverlayMode::External);
        assert!(settings.show_branding);
        assert!(settings.show_rois);
        assert!(settings.show_center_lines);
        assert!(settings.show_volume);
        settings.validate().expect("default should validate");
    }

    #[test]
    fn missing_show_center_lines_deserializes_as_true() {
        // Rows persisted before the field existed must heal to the default
        // rather than silently turning the guides off.
        let json = r#"{"enabled":true,"mode":"External","show_branding":true,
                       "show_rois":true,"show_volume":true}"#;
        let settings: OverlaySettings = serde_json::from_str(json).unwrap();
        assert!(settings.show_center_lines);
    }

    #[test]
    fn internal_mode_is_unavailable() {
        let settings = OverlaySettings {
            mode: OverlayMode::Internal,
            ..OverlaySettings::default()
        };
        assert_eq!(
            settings.validate(),
            Err(SettingsError::OverlayModeUnavailable)
        );
    }
}
