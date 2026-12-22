//! Tauri commands and supporting types for the `src/routes/developer/{preset-editor,live-ocr}`
//! dev workbenches. Split by concern — one file per concern:
//
// - `types.rs`        — `PreviewLine`, `PreviewResult`, `RoiPreviewResult`, `DevError`,
//                       `map_ocr_error`.
// - `encoding.rs`     — `encode_png_bytes`, `encode_base64_png`, `encode_base64_png_rgba`,
//                       `encode_base64`. All backed by reusable thread-local buffers so the
//                       continuous-mode preview does not reallocate every tick.
// - `capture.rs`      — `build_capture`, `capture_primary_png`, `capture_for_target`.
// - `load_image.rs`   — `load_image_as_base64_png` (was inline in old `dev_load_image_file`).
// - `engine.rs`       — `resolve_models_dir`, `ensure_loaded`, `run_ocr`. Loads the shared
//                       detector + recognizer singletons; used by both `ocr_preview` and
//                       `roi_preview`.
// - `pipeline_runner.rs` — `crop_roi`, `preprocess_roi`, `compose_overlay` (uses
//                       `image::imageops::overlay`), `apply_gates` (delegates to
//                       `gr_ocr::pipeline::filter_lines_by_gates`).
// - `roi_preview.rs`  — `dev_capture_frame`, `dev_capture_frame_for`,
//                       `dev_load_image_file`, `dev_roi_preview_from_image`.
// - `ocr_preview.rs`  — `dev_ocr_preview` (the live-OCR preview). Routes through `OcrPipeline`
//                       + `DetectorProxy` / `RecognizerProxy` over the shared model singletons
//                       + `DEV_PIPELINE_CACHE`.

pub mod capture;
pub mod encoding;
pub mod engine;
pub mod line_appearance;
pub mod load_image;
pub mod ocr_preview;
pub mod pipeline_runner;
pub mod roi_preview;
pub mod types;
