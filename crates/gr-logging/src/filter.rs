//! Computes the effective log filter directives.
//!
//! Level gating rules:
//! - `TRACE`  — local dev builds only (and only when developer mode is on).
//! - `DEBUG`  — dev and release builds, but only when developer mode is on.
//! - `INFO`/`WARN`/`ERROR` — always.

use tracing_subscriber::EnvFilter;

/// Noisy third-party targets pinned below the app level to keep logs readable.
///
/// `symphonia_*` emits a per-clip debug probe trail through every
/// OGG/MP3/FLAC decode. WARN/ERROR from these crates still reach the JSON file
/// for crash diagnosis, and a dev build can re-enable them via
/// `RUST_LOG=symphonia_core=debug,...`.
///
/// The directive list mirrors the full crate-name prefix and the most
/// chatty sub-modules so the filter keeps working if `tracing-log` surfaces a
/// more specific target than the top-level crate name.
const QUIET_TARGETS: &str = "sqlx=warn,tao=warn,wry=warn,hyper=warn,\
symphonia_core=warn,symphonia_format_ogg=warn,symphonia_format_isomp4=warn,symphonia_format_riff=warn,symphonia_format_wav=warn,symphonia_bundle_mp3=warn,symphonia_bundle_flac=warn,symphonia_bundle_ogg=warn,symphonia_bundle_isomp4=warn,symphonia_bundle_wav=warn,symphonia_codec_aac=warn,symphonia_codec_vorbis=warn,symphonia_codec_mp3=warn,symphonia_codec_flac=warn,symphonia_codec_pcm=warn,symphonia_codec_opus=warn,symphonia_metadata=warn,symphonia_utils_xiph=warn";

/// Pure mapping from build kind + developer-mode flag to an `EnvFilter`
/// directive string. Kept free of side effects so it can be unit-tested.
pub(crate) fn effective_directive(is_dev_build: bool, developer_mode: bool) -> String {
    let level = match (is_dev_build, developer_mode) {
        (true, true) => "trace",
        (false, true) => "debug",
        (_, false) => "info",
    };
    format!("{level},{QUIET_TARGETS}")
}

/// Builds the `EnvFilter` for the given configuration. In dev builds a non-empty
/// `RUST_LOG` overrides the computed directive to ease local debugging.
pub(crate) fn build_env_filter(is_dev_build: bool, developer_mode: bool) -> EnvFilter {
    if is_dev_build {
        if let Ok(raw) = std::env::var("RUST_LOG") {
            if !raw.trim().is_empty() {
                if let Ok(filter) = EnvFilter::try_new(&raw) {
                    return filter;
                }
            }
        }
    }
    EnvFilter::new(effective_directive(is_dev_build, developer_mode))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_only_in_dev_build_with_dev_mode() {
        assert!(effective_directive(true, true).starts_with("trace,"));
    }

    #[test]
    fn debug_in_release_when_dev_mode_on() {
        assert!(effective_directive(false, true).starts_with("debug,"));
    }

    #[test]
    fn info_when_dev_mode_off_regardless_of_build() {
        assert!(effective_directive(true, false).starts_with("info,"));
        assert!(effective_directive(false, false).starts_with("info,"));
    }

    #[test]
    fn quiets_noisy_targets() {
        let directive = effective_directive(false, false);
        for target in [
            "sqlx=warn",
            "symphonia_core=warn",
            "symphonia_format_ogg=warn",
            "symphonia_bundle_mp3=warn",
            "symphonia_bundle_flac=warn",
            "symphonia_codec_vorbis=warn",
        ] {
            assert!(directive.contains(target), "missing quiet target: {target}");
        }
    }
}
