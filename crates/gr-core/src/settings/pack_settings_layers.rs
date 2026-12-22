use crate::settings::{PackHookOverrides, PackOcrOverrides, PackSoundOverrides};
use crate::VoicePackSettings;

/// Layers a user's pack overrides on top of the pack author's own
/// `settings.json`, field by field: within each section, a field the user
/// has set wins, otherwise the pack author's value (if any) is kept, and
/// otherwise the field stays `None` so the runtime `effective_*` merge falls
/// back to the global setting.
///
/// Pure function, called once at session start before
/// [`crate::effective_sound`] / [`crate::effective`] merge the layered
/// result onto the global settings.
#[must_use]
pub fn layer(
    author: Option<&VoicePackSettings>,
    user: Option<&VoicePackSettings>,
) -> VoicePackSettings {
    VoicePackSettings {
        sound: layer_sound(
            author.and_then(|a| a.sound.as_ref()),
            user.and_then(|u| u.sound.as_ref()),
        ),
        ocr: layer_ocr(
            author.and_then(|a| a.ocr.as_ref()),
            user.and_then(|u| u.ocr.as_ref()),
        ),
        hook: layer_hook(
            author.and_then(|a| a.hook.as_ref()),
            user.and_then(|u| u.hook.as_ref()),
        ),
    }
}

fn layer_sound(
    author: Option<&PackSoundOverrides>,
    user: Option<&PackSoundOverrides>,
) -> Option<PackSoundOverrides> {
    if author.is_none() && user.is_none() {
        return None;
    }
    let layered = PackSoundOverrides {
        playback_speed: user
            .and_then(|u| u.playback_speed)
            .or_else(|| author.and_then(|a| a.playback_speed)),
        max_catch_up_speed: user
            .and_then(|u| u.max_catch_up_speed)
            .or_else(|| author.and_then(|a| a.max_catch_up_speed)),
    };
    (!layered.is_empty()).then_some(layered)
}

fn layer_ocr(
    author: Option<&PackOcrOverrides>,
    user: Option<&PackOcrOverrides>,
) -> Option<PackOcrOverrides> {
    if author.is_none() && user.is_none() {
        return None;
    }
    let layered = PackOcrOverrides {
        capture_interval: user
            .and_then(|u| u.capture_interval)
            .or_else(|| author.and_then(|a| a.capture_interval)),
        adaptive_capture: user
            .and_then(|u| u.adaptive_capture)
            .or_else(|| author.and_then(|a| a.adaptive_capture)),
        backoff_after_quiet_ticks: user
            .and_then(|u| u.backoff_after_quiet_ticks)
            .or_else(|| author.and_then(|a| a.backoff_after_quiet_ticks)),
        backoff_max_interval_ms: user
            .and_then(|u| u.backoff_max_interval_ms)
            .or_else(|| author.and_then(|a| a.backoff_max_interval_ms)),
        hold_skip_detection: user
            .and_then(|u| u.hold_skip_detection)
            .or_else(|| author.and_then(|a| a.hold_skip_detection)),
        hold_redetect_ticks: user
            .and_then(|u| u.hold_redetect_ticks)
            .or_else(|| author.and_then(|a| a.hold_redetect_ticks)),
        match_strategy: user
            .and_then(|u| u.match_strategy)
            .or_else(|| author.and_then(|a| a.match_strategy)),
        confidence_threshold: user
            .and_then(|u| u.confidence_threshold)
            .or_else(|| author.and_then(|a| a.confidence_threshold)),
        min_text_length: user
            .and_then(|u| u.min_text_length)
            .or_else(|| author.and_then(|a| a.min_text_length)),
        emission_similarity: user
            .and_then(|u| u.emission_similarity)
            .or_else(|| author.and_then(|a| a.emission_similarity)),
        stable_frames: user
            .and_then(|u| u.stable_frames)
            .or_else(|| author.and_then(|a| a.stable_frames)),
    };
    (!layered.is_empty()).then_some(layered)
}

fn layer_hook(
    author: Option<&PackHookOverrides>,
    user: Option<&PackHookOverrides>,
) -> Option<PackHookOverrides> {
    if author.is_none() && user.is_none() {
        return None;
    }
    let layered = PackHookOverrides {
        match_strategy: user
            .and_then(|u| u.match_strategy)
            .or_else(|| author.and_then(|a| a.match_strategy)),
    };
    (!layered.is_empty()).then_some(layered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::MatchStrategy;

    #[test]
    fn no_layers_yields_empty() {
        let out = layer(None, None);
        assert!(out.is_empty());
    }

    #[test]
    fn author_only_is_kept() {
        let author = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.3),
                ..Default::default()
            }),
            ..Default::default()
        };
        let out = layer(Some(&author), None);
        assert_eq!(out.sound.unwrap().playback_speed, Some(1.3));
    }

    #[test]
    fn user_field_wins_over_author_field() {
        let author = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.3),
                max_catch_up_speed: Some(1.5),
            }),
            ..Default::default()
        };
        let user = VoicePackSettings {
            sound: Some(PackSoundOverrides {
                playback_speed: Some(1.1),
                ..Default::default()
            }),
            ..Default::default()
        };
        let out = layer(Some(&author), Some(&user));
        let sound = out.sound.unwrap();
        // user touched playback_speed -> user wins
        assert_eq!(sound.playback_speed, Some(1.1));
        // user did not touch max_catch_up_speed -> author's value survives
        assert_eq!(sound.max_catch_up_speed, Some(1.5));
    }

    #[test]
    fn user_ocr_field_wins_over_author_ocr_field() {
        let author = VoicePackSettings {
            ocr: Some(PackOcrOverrides {
                capture_interval: Some(300),
                match_strategy: Some(MatchStrategy::WholeText),
                ..Default::default()
            }),
            ..Default::default()
        };
        let user = VoicePackSettings {
            ocr: Some(PackOcrOverrides {
                capture_interval: Some(150),
                ..Default::default()
            }),
            ..Default::default()
        };
        let out = layer(Some(&author), Some(&user));
        let ocr = out.ocr.unwrap();
        assert_eq!(ocr.capture_interval, Some(150));
        assert_eq!(ocr.match_strategy, Some(MatchStrategy::WholeText));
    }

    #[test]
    fn user_hook_field_wins_over_author_hook_field() {
        use crate::HookMatchStrategy;
        let author = VoicePackSettings {
            hook: Some(PackHookOverrides {
                match_strategy: Some(HookMatchStrategy::Exact),
            }),
            ..Default::default()
        };
        let user = VoicePackSettings {
            hook: Some(PackHookOverrides {
                match_strategy: Some(HookMatchStrategy::WholeText),
            }),
            ..Default::default()
        };
        let out = layer(Some(&author), Some(&user));
        assert_eq!(
            out.hook.unwrap().match_strategy,
            Some(HookMatchStrategy::WholeText)
        );
    }
}
