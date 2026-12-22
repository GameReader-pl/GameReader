use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::error::SettingsError;
use crate::settings::shortcut_action::ShortcutAction;

/// One keyboard shortcut binding — a [`ShortcutAction`] bound to an
/// accelerator string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ShortcutBinding {
    /// Action the accelerator triggers.
    pub action: ShortcutAction,
    /// Tauri / `tao` accelerator string (e.g. `"PageUp"`, `"Alt+D"`).
    pub accelerator: String,
}

/// Persisted keyboard shortcut list. One binding per
/// [`ShortcutAction::all`] variant; missing actions are backfilled by
/// [`Self::ensure_all_actions`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ShortcutsSettings {
    /// All current bindings (one per action plus any extras).
    pub bindings: Vec<ShortcutBinding>,
}

impl Default for ShortcutsSettings {
    fn default() -> Self {
        let bindings = ShortcutAction::all()
            .iter()
            .map(|action| ShortcutBinding {
                action: *action,
                accelerator: action.default_accelerator().to_owned(),
            })
            .collect();
        Self { bindings }
    }
}

impl ShortcutsSettings {
    /// Appends default bindings for any action missing from `bindings`. Used
    /// by `gr-db` on load so old persisted blobs pick up newly-introduced
    /// actions.
    pub fn ensure_all_actions(&mut self) {
        let existing: HashSet<ShortcutAction> =
            self.bindings.iter().map(|binding| binding.action).collect();
        self.bindings.extend(
            ShortcutAction::all()
                .iter()
                .filter(|action| !existing.contains(action))
                .map(|action| ShortcutBinding {
                    action: *action,
                    accelerator: action.default_accelerator().to_owned(),
                }),
        );
    }

    /// Rewrites bindings still carrying an accelerator that never worked —
    /// e.g. `SpeedUp`'s old default `"Ctrl+Plus"`, which the `global-hotkey`
    /// crate's parser silently rejects (it only recognizes `"Equal"`/`"="`
    /// for that key, not the word `"Plus"`). Only touches bindings still at
    /// the exact stale default; a user's own remap is left alone. Returns
    /// `true` if anything changed, so the caller knows whether to persist.
    pub fn heal_stale_defaults(&mut self) -> bool {
        const STALE: &[(ShortcutAction, &str)] = &[(ShortcutAction::SpeedUp, "Ctrl+Plus")];
        let mut changed = false;
        for binding in &mut self.bindings {
            for &(action, stale_accelerator) in STALE {
                if binding.action == action && binding.accelerator == stale_accelerator {
                    binding.accelerator = action.default_accelerator().to_owned();
                    changed = true;
                }
            }
        }
        changed
    }

    /// Rejects empty accelerators and duplicate bindings across the list.
    pub fn validate(&self) -> Result<(), SettingsError> {
        let mut seen: HashSet<&str> = HashSet::new();
        for binding in &self.bindings {
            if binding.accelerator.trim().is_empty() {
                return Err(SettingsError::InvalidAccelerator);
            }
            if !seen.insert(binding.accelerator.as_str()) {
                return Err(SettingsError::ShortcutConflict {
                    accelerator: binding.accelerator.clone(),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_settings_gain_home_and_preserve_session_rebinding() {
        let mut settings: ShortcutsSettings =
            serde_json::from_str(r#"{"bindings":[{"action":"VolumeUp","accelerator":"F1"}]}"#)
                .unwrap();
        settings.ensure_all_actions();
        let session = settings
            .bindings
            .iter_mut()
            .find(|binding| binding.action == ShortcutAction::ShowSession)
            .unwrap();
        assert_eq!(session.accelerator, "Home");
        session.accelerator = "F8".into();
        let mut restored: ShortcutsSettings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        restored.ensure_all_actions();
        assert_eq!(restored, settings);
        assert!(!restored
            .bindings
            .iter()
            .any(|binding| binding.accelerator == "Home"));
        assert_eq!(
            ShortcutsSettings::default()
                .bindings
                .iter()
                .find(|binding| binding.action == ShortcutAction::ShowSession)
                .unwrap()
                .accelerator,
            "Home"
        );
    }

    #[test]
    fn default_validates_and_covers_all_actions() {
        let settings = ShortcutsSettings::default();
        settings.validate().expect("default should validate");

        let expected: std::collections::HashSet<ShortcutAction> =
            ShortcutAction::all().iter().copied().collect();
        let actual: std::collections::HashSet<ShortcutAction> =
            settings.bindings.iter().map(|b| b.action).collect();
        assert_eq!(actual, expected);

        for binding in &settings.bindings {
            assert_eq!(binding.accelerator, binding.action.default_accelerator());
        }
    }

    #[test]
    fn legacy_settings_gain_skip_and_preserve_its_remap() {
        let mut settings: ShortcutsSettings =
            serde_json::from_str(r#"{"bindings":[{"action":"VolumeUp","accelerator":"F1"}]}"#)
                .unwrap();
        settings.ensure_all_actions();
        let skip = settings
            .bindings
            .iter_mut()
            .find(|b| b.action == ShortcutAction::Skip)
            .unwrap();
        assert_eq!(skip.accelerator, "End");
        skip.accelerator = "F9".into();
        let mut restored: ShortcutsSettings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        restored.ensure_all_actions();
        restored.validate().unwrap();
        assert_eq!(restored, settings);
        assert_eq!(restored.bindings[0].accelerator, "F1");
    }

    #[test]
    fn ensure_all_actions_appends_missing_defaults_once() {
        let mut settings = ShortcutsSettings {
            bindings: vec![
                ShortcutBinding {
                    action: ShortcutAction::VolumeUp,
                    accelerator: "F1".into(),
                },
                ShortcutBinding {
                    action: ShortcutAction::VolumeDown,
                    accelerator: "F2".into(),
                },
            ],
        };

        settings.ensure_all_actions();
        settings.ensure_all_actions();

        assert_eq!(settings.bindings.len(), ShortcutAction::all().len());
        assert_eq!(
            settings.bindings[2],
            ShortcutBinding {
                action: ShortcutAction::ToggleOverlay,
                accelerator: "Alt+D".into(),
            }
        );
        assert_eq!(
            settings.bindings[3],
            ShortcutBinding {
                action: ShortcutAction::SpeedUp,
                accelerator: "Ctrl+Equal".into(),
            }
        );
        assert_eq!(
            settings.bindings[4],
            ShortcutBinding {
                action: ShortcutAction::SpeedDown,
                accelerator: "Ctrl+Minus".into(),
            }
        );
        assert_eq!(
            settings.bindings[5],
            ShortcutBinding {
                action: ShortcutAction::ToggleRoiEditMode,
                accelerator: "Ctrl+Alt+R".into(),
            }
        );
    }

    #[test]
    fn heal_stale_defaults_rewrites_ctrl_plus_speed_up() {
        let mut settings = ShortcutsSettings::default();
        settings.bindings[3].accelerator = "Ctrl+Plus".into();

        assert!(settings.heal_stale_defaults());
        assert_eq!(settings.bindings[3].accelerator, "Ctrl+Equal");
        // Idempotent: nothing left to heal on a second pass.
        assert!(!settings.heal_stale_defaults());
    }

    #[test]
    fn heal_stale_defaults_leaves_user_remap_alone() {
        let mut settings = ShortcutsSettings::default();
        settings.bindings[3].accelerator = "Ctrl+Shift+K".into();

        assert!(!settings.heal_stale_defaults());
        assert_eq!(settings.bindings[3].accelerator, "Ctrl+Shift+K");
    }

    #[test]
    fn validate_detects_duplicate_accelerator() {
        let mut settings = ShortcutsSettings::default();
        settings.bindings[0].accelerator = "F1".to_owned();
        settings.bindings[1].accelerator = "F1".to_owned();

        let err = settings.validate().unwrap_err();
        assert!(matches!(err, SettingsError::ShortcutConflict { .. }));
    }

    #[test]
    fn validate_rejects_empty_accelerator() {
        let mut settings = ShortcutsSettings::default();
        settings.bindings[0].accelerator = "   ".to_owned();

        let err = settings.validate().unwrap_err();
        assert!(matches!(err, SettingsError::InvalidAccelerator));
    }

    #[test]
    fn validate_accepts_unique_accelerators() {
        let mut settings = ShortcutsSettings::default();
        settings.bindings[0].accelerator = "F1".to_owned();
        settings.bindings[1].accelerator = "F2".to_owned();

        settings
            .validate()
            .expect("unique accelerators should validate");
    }
}
