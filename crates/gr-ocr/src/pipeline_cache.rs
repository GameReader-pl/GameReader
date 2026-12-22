//! Reusable [`OcrPipeline`] cache, keyed by a stable `(preset, roi, settings)`
//! tuple. The dev preview command keeps one process-global cache so that
//! continuous-mode ticks reuse the per-ROI FSM + emission gate instead of
//! paying the allocation cost every tick.
//!
//! To keep growth bounded when the operator switches presets, callers prune
//! entries outside the active preset via [`PipelineCache::retain_preset`]
//! before each preview run.

use std::collections::HashMap;
use std::sync::Arc;

use gr_core::{OcrSettings, PresetId};
use parking_lot::Mutex;

use crate::pipeline::OcrPipeline;

/// Stable cache key. Composed of `preset_id`, `roi_name`, and the four
/// pipeline settings (`capture_interval`, `confidence_threshold`,
/// `min_text_length`, `emission_similarity`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PipelineKey {
    pub preset_id: PresetId,
    pub roi_name: String,
    pub settings_fingerprint: u64,
}

impl PipelineKey {
    pub fn from(preset_id: PresetId, roi_name: impl Into<String>, settings: &OcrSettings) -> Self {
        Self {
            preset_id,
            roi_name: roi_name.into(),
            settings_fingerprint: fingerprint_settings(settings),
        }
    }
}

/// Thread-safe reusable pipeline cache.
#[derive(Debug, Default)]
pub struct PipelineCache {
    inner: Mutex<HashMap<PipelineKey, Arc<Mutex<OcrPipeline>>>>,
}

impl PipelineCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the pipeline for `key`, building it via `build` if absent.
    /// The returned `Arc<Mutex<…>>` is reused on subsequent hits so per-ROI
    /// FSM + emission state survive across calls.
    pub fn get_or_create<F>(&self, key: PipelineKey, build: F) -> Arc<Mutex<OcrPipeline>>
    where
        F: FnOnce() -> OcrPipeline,
    {
        let mut guard = self.inner.lock();
        if let Some(existing) = guard.get(&key) {
            return Arc::clone(existing);
        }
        let arc = Arc::new(Mutex::new(build()));
        guard.insert(key, Arc::clone(&arc));
        arc
    }

    /// Drop every cached pipeline. Useful for tests.
    pub fn clear(&self) {
        self.inner.lock().clear();
    }

    /// Evict cached pipelines that don't belong to the active preset — keep only
    /// entries whose `preset_id` matches, whose `roi_name` is one of
    /// `roi_names`, and whose settings fingerprint matches the current
    /// `settings`. Called before a preview run so the cache can't grow without
    /// bound as the operator edits / switches presets or tweaks settings.
    pub fn retain_preset(
        &self,
        preset_id: &PresetId,
        roi_names: &[String],
        settings: &OcrSettings,
    ) {
        let fp = fingerprint_settings(settings);
        self.inner.lock().retain(|k, _| {
            &k.preset_id == preset_id
                && k.settings_fingerprint == fp
                && roi_names.iter().any(|n| n == &k.roi_name)
        });
    }

    /// Number of cached pipelines.
    pub fn len(&self) -> usize {
        self.inner.lock().len()
    }

    /// `true` when no pipelines are cached.
    pub fn is_empty(&self) -> bool {
        self.inner.lock().is_empty()
    }
}

/// Mix the settings fields into a `u64` fingerprint without pulling in a
/// new hash dependency. `OcrSettings` already implements `PartialEq`; we
/// convert each relevant field to bits and fold them through an FNV-1a mix.
fn fingerprint_settings(settings: &OcrSettings) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325; // FNV-1a offset basis
    mix(&mut hash, &settings.capture_interval.to_le_bytes());
    mix(&mut hash, &settings.confidence_threshold.to_le_bytes());
    mix(&mut hash, &settings.min_text_length.to_le_bytes());
    mix(&mut hash, &settings.emission_similarity.to_le_bytes());
    mix(&mut hash, &settings.stable_frames.to_le_bytes());
    let strategy_tag: u64 = match settings.match_strategy {
        gr_core::settings::MatchStrategy::WholeText => 1,
        gr_core::settings::MatchStrategy::Typewriter => 2,
        gr_core::settings::MatchStrategy::StartsWith => 3,
    };
    mix(&mut hash, &strategy_tag.to_le_bytes());
    hash
}

fn mix(hash: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *hash ^= *b as u64;
        *hash = hash.wrapping_mul(0x100000001b3); // FNV-1a prime
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mocks::{MockDetector, MockRecognizer};
    use crate::settings::PipelineSettings;

    fn empty_settings() -> OcrSettings {
        OcrSettings::default()
    }

    fn build_empty() -> OcrPipeline {
        OcrPipeline::new(
            Box::new(MockDetector::new(Vec::new())),
            Box::new(MockRecognizer::new(Vec::new())),
            PipelineSettings::from_ocr_settings(&empty_settings()),
        )
    }

    #[test]
    fn identical_settings_produce_identical_fingerprints() {
        let a = OcrSettings {
            capture_interval: 500,
            confidence_threshold: 0.85,
            min_text_length: 2,
            emission_similarity: 0.85,
            stable_frames: 0,
            ..OcrSettings::default()
        };
        let b = a.clone();
        assert_eq!(
            fingerprint_settings(&a),
            fingerprint_settings(&b),
            "same settings → same fingerprint"
        );
    }

    #[test]
    fn distinct_settings_produce_distinct_fingerprints() {
        let a = OcrSettings {
            confidence_threshold: 0.5,
            ..OcrSettings::default()
        };
        let b = OcrSettings {
            confidence_threshold: 0.7,
            ..OcrSettings::default()
        };
        assert_ne!(fingerprint_settings(&a), fingerprint_settings(&b));
    }

    #[test]
    fn retain_preset_evicts_stale_settings_fingerprints() {
        let cache = PipelineCache::new();
        let preset_id = PresetId::from_string("00000000-0000-0000-0000-000000000001").unwrap();
        let old_settings = OcrSettings {
            confidence_threshold: 0.5,
            ..OcrSettings::default()
        };
        let new_settings = OcrSettings {
            confidence_threshold: 0.7,
            ..OcrSettings::default()
        };
        cache.get_or_create(
            PipelineKey::from(preset_id.clone(), "roi-1", &old_settings),
            build_empty,
        );
        cache.get_or_create(
            PipelineKey::from(preset_id.clone(), "roi-1", &new_settings),
            build_empty,
        );
        assert_eq!(cache.len(), 2);
        cache.retain_preset(&preset_id, &["roi-1".to_owned()], &new_settings);
        assert_eq!(cache.len(), 1, "stale-settings entry evicted");
    }

    #[test]
    fn cache_reuses_pipeline_for_same_key() {
        let cache = PipelineCache::new();
        let k1 = PipelineKey::from(
            PresetId::from_string("00000000-0000-0000-0000-000000000001").unwrap(),
            "roi-1",
            &empty_settings(),
        );
        let arc1 = cache.get_or_create(k1.clone(), build_empty);
        let arc2 = cache.get_or_create(k1, build_empty);
        assert!(Arc::ptr_eq(&arc1, &arc2), "same key reuses pipeline");
        assert_eq!(cache.len(), 1);
    }
}
