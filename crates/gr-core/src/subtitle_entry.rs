use crate::SubtitleId;

/// One subtitle line from a voice pack's `subtitles.json`. Carries the stable
/// [`SubtitleId`] used to look up its audio clip at play time.
///
/// A line may carry a single default `text` (legacy) or a map of
/// `text_<locale>` variants (`text_pl`, `text_en`, ...). The default `text`
/// is used as the fallback when a requested language is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleEntry {
    /// Stable id used as the audio-clip filename stem (`audio/{id}.opus`).
    pub id: SubtitleId,
    /// Subtitle text as authored. Always present; it is the fallback when a
    /// per-language variant is not available.
    pub text: String,
    /// Per-locale text variants keyed by lower-case locale (e.g. "pl", "en").
    /// A resolved sidecar row has an empty slice without a per-row map.
    pub texts: Box<[(String, String)]>,
}

impl SubtitleEntry {
    /// Resolve the subtitle text for a given language.
    ///
    /// * If `language` is `None` or empty, returns the default `text`.
    /// * If a variant for the requested language exists, returns it.
    /// * Otherwise falls back to the default `text`.
    #[must_use]
    pub fn text_for(&self, language: Option<&str>) -> &str {
        self.variant(language).unwrap_or(&self.text)
    }

    pub(crate) fn variant(&self, language: Option<&str>) -> Option<&str> {
        let lang = language.map(str::trim).filter(|s| !s.is_empty())?;
        self.texts
            .iter()
            .find(|(key, _)| key == lang)
            .map(|(_, text)| text.as_str())
    }

    /// All language codes present in this entry, excluding the default `text`.
    #[must_use]
    pub fn languages(&self) -> Vec<&str> {
        self.texts.iter().map(|(key, _)| key.as_str()).collect()
    }
}
