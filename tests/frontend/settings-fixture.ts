import type { AllSettings_Serialize } from "#lib/bindings.ts";

export const allSettings = (): AllSettings_Serialize => ({
  system: {
    check_updates_automatically: true,
    minimize_to_tray: true,
    destroy_window_on_session_start: true,
    suppress_last_subtitle_replay: true,
    ui_scale_percent: 100,
  },
  sound: {
    output_device_id: null,
    volume: 100,
    playback_speed: null,
    max_catch_up_speed: null,
    max_queued_clips: 3,
    audio_ducking: true,
    mute_level: 50,
    sfx_enabled: true,
    sfx_volume: 50,
  },
  ocr: {
    capture_interval: 250,
    confidence_threshold: 0.85,
    min_text_length: 2,
    emission_similarity: 0.85,
    stable_frames: 0,
  },
  overlay: {
    enabled: true,
    mode: "External",
    show_branding: true,
    show_rois: true,
    show_center_lines: true,
    show_volume: true,
  },
  developer: { developer_mode: false },
  shortcuts: {
    bindings: [
      { action: "VolumeUp", accelerator: "PageUp" },
      { action: "VolumeDown", accelerator: "PageDown" },
      { action: "ShowSession", accelerator: "Home" },
      { action: "Skip", accelerator: "End" },
    ],
  },
  library: { library_path: null },
});
