//! `gr-core` — pure domain types and allocation-free subtitle matcher state.
//!
//! No I/O, no platform, no behavior. Defines the `SettingsRepository` /
//! `VoicePackRepository` traits (static dispatch), `MatchStrategy` /
//! `HookMatchStrategy` enums, the session-resolved `MatchingMode`, and the
//! session ports (`VoicePackLoader`, `LoadedVoicePack`, `AudioEngine`,
//! `SubtitleProvider`, `DetectionSink`, `SessionEventSink`, `AudioDucking`,
//! consumed via `Arc<dyn …>`).
//!
//! See `crates/gr-core/AGENTS.md` for the full file layout / domain contract.

#![deny(missing_docs)]
#![deny(rustdoc::broken_intra_doc_links)]

/// Canonical filenames inside a voice-pack zip archive. Re-exported from the
/// private `pack_layout` module so downstream crates use a single name per
/// entry (`MANIFEST_ENTRY`, `SETTINGS_ENTRY`, …).
pub mod pack_layout;
/// Catalog + repository surface (catalog query / fetcher / store / entry /
/// URL / id types).
pub mod repository;
/// Session ports (`VoicePackLoader`, `LoadedVoicePack`, `AudioEngine`,
/// `SubtitleProvider`, `DetectionSink`, `SessionEventSink`, `AudioDucking`)
/// plus session value types (`AudioClip`, `DetectedSubtitle`, `SessionError`,
/// `SessionStatus`, `SubtitleSource`).
pub mod session;
/// Domain types for the four persisted application settings categories plus
/// per-pack overrides and shortcuts.
pub mod settings;
/// `VoicePackRepository` persistence port — see the private
/// `voice_pack_repository` module.
pub mod voice_pack_repository;

mod app_update;
mod capture_target;
mod center_line_filter;
mod effective_ocr_settings;
mod effective_sound_settings;
mod embedded_plugin;
mod hook_match_strategy;
mod line_appearance;
mod manifest_requirement;
mod matching;
mod multi_line_tracking;
mod name;
mod overlay;
mod overlay_status;
mod pack_identity;
mod pack_override_section;
mod pack_overrides;
mod pack_overrides_repository;
mod pack_settings_view;
mod pe;
mod platform;
mod preprocessing_step;
mod preset_error;
mod preset_id;
mod roi;
mod roi_geometry;
mod roi_preset;
mod round;
mod serde_helpers;
mod shortcut_status;
mod signal_detection;
mod speaker_label;
mod strip_speaker_prefix;
mod subtitle_entry;
mod subtitle_id;
mod subtitles_file;
mod tts_engine;
mod ui_scale;
mod version;
mod voice_pack;
mod voice_pack_error;
mod voice_pack_id;
mod voice_pack_manifest;

pub use app_update::{
    AppUpdatePhase, AppUpdateStatus, DownloadProgress, InstallGate, InstallPermit, PromptWindow,
    UpdateChannel, UpdateError, UpdateErrorKind, UpdateInfo, UpdateProgress, UpdateSource,
    UpdateStatusSink,
};
pub use capture_target::{
    CaptureDeviceInfo, CaptureTarget, CaptureTargetInfo, CaptureThumbnail, MonitorInfo, WindowInfo,
};
pub use center_line_filter::{CenterLineBand, CenterLineFilter};
pub use effective_ocr_settings::effective;
pub use effective_sound_settings::effective_sound;
pub use embedded_plugin::EmbeddedPlugin;
pub use hook_match_strategy::HookMatchStrategy;
pub use line_appearance::{
    LineAppearance, LineBackgroundRule, LineHeightRange, LineInkRule, DEFAULT_INK_MIN_RATIO,
    MAX_APPEARANCE_COLORS,
};
pub use manifest_requirement::ManifestRequirement;
pub use matching::{
    build_matcher, resolve_speaker_strip, segment_lines, segment_lines_starts_with,
    subtitle_fragment_range, subtitle_phrase_range_in, FrameMeta, MatchOutcome, MatchResult,
    Matcher, MatchingMode, SegmentHit, StartsWithMatcher, TypewriterConfig, TypewriterMatcher,
    WholeTextMatcher, ANCHOR_SLACK_CHARS, FREE_ALIGN_MIN_CHARS,
};
pub use multi_line_tracking::{
    MultiLineTracking, COALESCE_FRAMES_MAX, FORGET_FRAMES_MAX, FORGET_FRAMES_MIN,
};
pub use name::Name;
pub use overlay::{
    ActiveRoi, OverlayError, OverlayPresenter, OverlayRoi, OverlayRoiSource, OverlayScene,
    TargetGeometry,
};
pub use overlay_status::{
    OverlayOperationalStatus, OverlayRecoveryAction, OverlayRuntimeState, OverlayStatusSink,
};
pub use pack_identity::PackIdentity;
pub use pack_layout::{
    AUDIO_DIR, COVER_CANDIDATES, IMAGES_DIR, MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY,
    SETTINGS_ENTRY, SUBTITLES_ENTRY,
};
pub use pack_override_section::PackOverrideSection;
pub use pack_overrides::PackOverrides;
pub use pack_overrides_repository::PackOverridesRepository;
pub use pack_settings_view::PackSettingsView;
pub use pe::arch_from_pe;
pub use platform::PlatformCapabilities;
pub use preprocessing_step::{
    Interpolation, MorphNorm, MorphOp, PreprocessingStep, PreprocessingStepError, ResizeMode,
    ThresholdMethod,
};
pub use preset_error::PresetError;
pub use preset_id::PresetId;
pub use repository::{
    is_official_repository_url, ArtifactDownloader, CatalogFetcher, CatalogIndex, CatalogItemView,
    CatalogPage, CatalogQuery, CatalogSource, ContentType, EntryMeta, LibraryQuery, PluginArch,
    ProgressCallback, Repository, RepositoryCatalog, RepositoryError, RepositoryId,
    RepositoryStore, RepositoryUrl, RepositoryUrlError, RootIndex, SortDir, SortField,
    VoicePackEntry, OFFICIAL_REPOSITORY_NAME, OFFICIAL_REPOSITORY_URL, SUPPORTED_SCHEMA_MAJOR,
};
pub use roi::{PixelRect, RoiRect};
pub use roi_geometry::{ReferenceFrame, RoiAnchor, RoiGeometry, RoiSpec};
pub use roi_preset::RoiPreset;
pub use round::round2;
pub use session::{
    AudioClip, AudioDucking, AudioEngine, DetectedSubtitle, DetectionSink, DuckingScope,
    LoadedVoicePack, PlaybackInfo, SessionError, SessionEventSink, SessionId, SessionStatus,
    SubtitleProvider, SubtitleSource, VoicePackLoader,
};
pub use settings::{
    layer_pack_settings, AllSettings, DeveloperSettings, LibrarySettings, MatchStrategy,
    OcrSettings, OverlayMode, OverlaySettings, PackHookOverrides, PackOcrOverrides,
    PackSoundOverrides, Preset, SettingsError, SettingsRepository, ShortcutAction,
    ShortcutActionParseError, ShortcutBinding, ShortcutsSettings, SoundSettings, SystemSettings,
    VoicePackSettings,
};
pub use shortcut_status::{
    ShortcutBackend, ShortcutBindingState, ShortcutBindingStatus, ShortcutRuntimeState,
    ShortcutStatus,
};
pub use signal_detection::{
    luma, Hsv, HsvTolerance, MaskTerm, MaskVariant, OutlineRule, SignalCombinator,
    SignalDetectionError, SubtitleDetectionConfig, SubtitleSignal, TermProblem, MAX_HUE_TOLERANCE,
    MAX_MASK_TERMS, MAX_MASK_VARIANTS, MAX_OUTLINE_RADIUS, MAX_VARIANT_SIGNALS,
};
pub use speaker_label::{
    is_name_line, strip_bracket_prefix, LabelTemplate, LabelTemplateError, SpeakerLabel,
    SpeakerLabelPattern, SpeakerLabelRules, SpeakerLineColor, DEFAULT_LINE_COLOR_MIN_RATIO,
    MAX_CUSTOM_PATTERNS, MAX_CUSTOM_PATTERN_LEN, MAX_LINE_COLORS, NAME_PLACEHOLDER,
};
pub use strip_speaker_prefix::strip_speaker_prefix;
pub use subtitle_entry::SubtitleEntry;
pub use subtitle_id::SubtitleId;
pub use subtitles_file::{default_language, PrefixHit, SubtitlesError, SubtitlesFile};
pub use tts_engine::TtsEngine;
pub use ui_scale::UiScale;
pub use version::{Version, VersionError};
pub use voice_pack::VoicePack;
pub use voice_pack_error::VoicePackError;
pub use voice_pack_id::VoicePackId;
pub use voice_pack_manifest::{ManifestError, VoicePackManifest};
pub use voice_pack_repository::VoicePackRepository;
