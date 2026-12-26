//! Synchronous OCR pipeline. The async `OcrSubtitleProvider` wraps this in
//! three tokio tasks. The pipeline is stateless across ROIs (each ROI has its
//! own `Pipeline` instance with its own FSM + per-ROI state).

use std::collections::HashMap;
use std::time::Instant;

use gr_core::RoiPreset;
use image::DynamicImage;

use crate::debouncer::SubtitleDebouncer;
use crate::emission_gate::EMISSION_MERGE_WINDOW_MS;
use crate::engine::{join_crops, TextDetector, TextRecognizer};
use crate::fsm::FsmStatus;
use crate::gates::{post_detect_gate, pre_detect_gate, GateStats, PreDetectDecision, RoiGateState};
use crate::line_filter::{filter_lines_by_gates, join_lines, sort_reading_order, RejectReason};
use crate::line_tracker::RoiLineTracker;
use crate::preprocess::Pipeline;
use crate::preview::{PreviewImages, PreviewTimings, RecognizeOutcome};
use crate::preview_diagnostics::{
    sort_diagnostics, FrameDiagnostics, FrameVerdict, LineDiagnostic, LineVerdict,
};
use crate::sdr_colors::SdrColors;
use crate::settings::PipelineSettings;
use crate::types::{OcrError, OcrTextLine};

/// Mean line confidence; `0.0` for an empty slice. Shared by both debounce
/// modes so an emission's confidence means the same thing either way.
fn mean_confidence(lines: &[OcrTextLine]) -> f32 {
    if lines.is_empty() {
        return 0.0;
    }
    lines.iter().map(|l| l.confidence).sum::<f32>() / lines.len() as f32
}

/// What Stages 7 + 8 did with one frame's kept lines.
struct Debounced {
    lines: Vec<OcrTextLine>,
    fsm_ms: f64,
    emission_ms: f64,
    /// Why the frame did or did not emit, for the dev preview.
    verdict: FrameVerdict,
}

/// `FrameVerdict::Emitted` with the emission count.
fn emitted_verdict(lines: &[OcrTextLine]) -> FrameVerdict {
    FrameVerdict::Emitted {
        count: u32::try_from(lines.len()).unwrap_or(u32::MAX),
    }
}

/// The verdict of a frame a gate dropped before any line was kept: `gate`,
/// unless the debounce still emitted something on the disappear path.
fn quiet_verdict(debounced: &Debounced, gate: FrameVerdict) -> FrameVerdict {
    if debounced.lines.is_empty() {
        gate
    } else {
        emitted_verdict(&debounced.lines)
    }
}

/// Synchronous OCR pipeline. One `Pipeline` instance is reused per ROI across
/// ticks. Holds the two models (detector + recognizer) plus the per-ROI
/// change-detection and debounce state.
#[derive(Debug)]
pub struct OcrPipeline {
    detector: Box<dyn TextDetector>,
    recognizer: Box<dyn TextRecognizer>,
    debouncer: SubtitleDebouncer,
    settings: PipelineSettings,
    /// Consolidated per-ROI gate state — the same [`RoiGateState`] the async
    /// provider keeps, driven through the same shared gate functions, so the
    /// two paths cannot drift.
    gate_state: HashMap<String, RoiGateState>,
    /// Gate-outcome counters (same struct the async provider logs); the dev
    /// preview can read them for diagnostics.
    stats: GateStats,
    /// Per-ROI last recognized lines, replayed into the debouncer for
    /// `Unchanged` frames so its state stays alive without re-running OCR.
    /// Kept unjoined because multi-line tracking needs the individual lines
    /// while the joined FSM needs only their concatenation.
    last_rec: HashMap<String, Vec<OcrTextLine>>,
    /// Per-ROI line verdicts of the last frame that ran recognition, shown
    /// again when the crop-signature gate replays that reading. Only filled
    /// on the dev-preview path.
    last_line_diagnostics: HashMap<String, Vec<LineDiagnostic>>,
}

impl OcrPipeline {
    #[must_use]
    pub fn new(
        detector: Box<dyn TextDetector>,
        recognizer: Box<dyn TextRecognizer>,
        settings: PipelineSettings,
    ) -> Self {
        Self {
            debouncer: SubtitleDebouncer::new(
                settings.emission_similarity,
                settings.stable_frames,
                settings.is_typewriter(),
            ),
            detector,
            recognizer,
            settings,
            gate_state: HashMap::new(),
            stats: GateStats::default(),
            last_rec: HashMap::new(),
            last_line_diagnostics: HashMap::new(),
        }
    }

    /// Reset per-ROI runtime state. Called when the active preset changes.
    pub fn reset_state(&mut self) {
        self.debouncer.clear();
        self.gate_state.clear();
        self.last_rec.clear();
        self.last_line_diagnostics.clear();
    }

    /// Gate-outcome counters accumulated by this pipeline instance.
    #[must_use]
    pub fn gate_stats(&self) -> &GateStats {
        &self.stats
    }

    /// Run Stage 7 (the ROI's debounce mode) + Stage 8 (the emission ring) for
    /// one frame's kept lines, returning what the pipeline would emit plus the
    /// split stage timings. An empty `lines` drives the disappear path.
    ///
    /// Each returned entry is one emission — for a multi-line ROI that is one
    /// *run*, carrying its joined text, so the dev preview shows exactly what
    /// the live session would hand the pack.
    fn debounce_timed(&mut self, roi: &RoiPreset, lines: &[OcrTextLine]) -> Debounced {
        match roi.multi_line.as_ref() {
            None => {
                let text = join_lines(lines, |l| l.text.as_str());
                let confidence = mean_confidence(lines);
                let fsm_start = Instant::now();
                let transition = self.debouncer.fsm_transition(&roi.name, &text, confidence);
                let fsm_ms = fsm_start.elapsed().as_secs_f64() * 1_000.0;
                let emission_start = Instant::now();
                let (emitted, verdict) = if !transition.emits() {
                    let verdict = match self.debouncer.fsm_status(&roi.name) {
                        FsmStatus::Confirming { seen, needed } => {
                            FrameVerdict::AwaitingConfirmation { seen, needed }
                        }
                        FsmStatus::Showing => FrameVerdict::AlreadyEmitted,
                        FsmStatus::Idle => FrameVerdict::NoTransition,
                    };
                    (Vec::new(), verdict)
                } else if self.debouncer.gate_emit(&roi.name, &text) {
                    let lines = vec![OcrTextLine::new(text, confidence)];
                    let verdict = emitted_verdict(&lines);
                    (lines, verdict)
                } else {
                    let window_ms = u32::try_from(EMISSION_MERGE_WINDOW_MS).unwrap_or(u32::MAX);
                    (Vec::new(), FrameVerdict::Duplicate { window_ms })
                };
                let emission_ms = emission_start.elapsed().as_secs_f64() * 1_000.0;
                Debounced {
                    lines: emitted,
                    fsm_ms,
                    emission_ms,
                    verdict,
                }
            }
            Some(config) => {
                // A preview frame is a **still, not a stream**. The operator is
                // asking "what utterances does this frame contain?" and must get
                // the same answer however many times the preview runs — they
                // click `Czytaj OCR` repeatedly and re-run it after every
                // pipeline edit. So the tracker runs fresh per call and the
                // frame is fed until the coalesce window is satisfied.
                //
                // The cross-frame state and the 2 s emission ring that the live
                // session needs would make this answer depend on how often the
                // operator clicked, and on what the detector produced during
                // earlier edits — which reads as the editor miscounting a
                // wrapped line. The *grouping* still goes through the one
                // `RoiLineTracker::observe` the session uses, so the part that
                // must not drift cannot.
                let track_start = Instant::now();
                let mut tracker = RoiLineTracker::new(
                    config.clone(),
                    f64::from(self.settings.emission_similarity),
                );
                let mut runs = Vec::new();
                for _ in 0..=config.coalesce_frames.max(1) {
                    runs.extend(tracker.observe(lines));
                }
                let fsm_ms = track_start.elapsed().as_secs_f64() * 1_000.0;
                let emission_start = Instant::now();
                let emitted: Vec<OcrTextLine> = runs
                    .into_iter()
                    .filter_map(|run| {
                        let text = join_lines(&run.lines, |l| l.text.as_str());
                        if text.is_empty() {
                            return None;
                        }
                        let mut line = OcrTextLine::new(text, mean_confidence(&run.lines));
                        // The run's first line places it, so the preview overlay
                        // can still draw the emission where it was read.
                        line.bbox = run.lines.first().and_then(|l| l.bbox);
                        Some(line)
                    })
                    .collect();
                let emission_ms = emission_start.elapsed().as_secs_f64() * 1_000.0;
                let verdict = if emitted.is_empty() {
                    FrameVerdict::NoTransition
                } else {
                    emitted_verdict(&emitted)
                };
                Debounced {
                    lines: emitted,
                    fsm_ms,
                    emission_ms,
                    verdict,
                }
            }
        }
    }

    /// Run one ROI's worth of stages. Returns the emissions the gates decided
    /// to publish — empty for "frame dropped" or "no transition", and possibly
    /// several for a multi-line ROI showing more than one new utterance.
    pub fn recognize_one(
        &mut self,
        roi: &RoiPreset,
        crop: &DynamicImage,
    ) -> Result<Vec<OcrTextLine>, OcrError> {
        self.recognize_one_with_timings(roi, crop, None)
            .map(|r| r.lines)
    }

    /// Same pipeline as [`Self::recognize_one`] but also returns per-stage
    /// wall-clock durations. Used by the dev-preview command so the operator
    /// can see where the time goes. The `total_ms` field covers the entire
    /// call; stage fields are measured independently so they sum to it.
    pub fn recognize_one_with_timings(
        &mut self,
        roi: &RoiPreset,
        crop: &DynamicImage,
        images: Option<&mut PreviewImages>,
    ) -> Result<RecognizeOutcome, OcrError> {
        self.recognize_capture(roi, crop, None, images)
    }

    /// [`Self::recognize_one_with_timings`] for a live capture, whose colours
    /// may have to be read through `sdr_colors` (see
    /// [`crate::ScreenCapture::sdr_colors`]).
    pub fn recognize_capture(
        &mut self,
        roi: &RoiPreset,
        crop: &DynamicImage,
        sdr_colors: Option<&SdrColors>,
        mut images: Option<&mut PreviewImages>,
    ) -> Result<RecognizeOutcome, OcrError> {
        let total_start = Instant::now();
        let rule_colors = sdr_colors.and_then(|colors| colors.rule_colors(crop, roi));
        let color_crop = rule_colors.as_ref().map_or(crop, |c| &c.image);
        // Diagnostics beyond the frame verdict (signal figures, per-line
        // verdicts, every removed line read) are paid for only when the caller
        // asked for preview images — the `recognize_one` wrapper passes `None`.
        let keep_raw = images.is_some();

        let signal_cfg = roi
            .signal_detection
            .as_ref()
            .filter(|c| !c.signals.is_empty());
        let signal_evaluation = match signal_cfg {
            Some(cfg) if keep_raw => Some(crate::signal_mask::evaluate(color_crop, cfg)),
            _ => None,
        };

        let phash_ms = {
            let phash_start = Instant::now();
            let pipeline = Pipeline::from_steps(&roi.preprocessing);
            let decision = {
                let state = self.gate_state.entry(roi.name.clone()).or_default();
                pre_detect_gate(&roi.name, state, color_crop, signal_cfg, &self.stats)
            };
            let phash_ms = phash_start.elapsed().as_secs_f64() * 1_000.0;
            match decision {
                PreDetectDecision::NoText => {
                    self.last_rec.remove(&roi.name);
                    // The gate already cleared this ROI's anchors.
                    let debounced = self.debounce_timed(roi, &[]);
                    let verdict = quiet_verdict(&debounced, FrameVerdict::SignalMask);
                    return Ok(RecognizeOutcome {
                        lines: debounced.lines,
                        recognized_raw: Vec::new(),
                        rejected_text: None,
                        rejected_confidence: None,
                        rejected_reason: None,
                        diagnostics: FrameDiagnostics::without_lines(verdict),
                        signal_evaluation,
                        timings: PreviewTimings::early_exit(
                            phash_ms,
                            debounced.fsm_ms,
                            debounced.emission_ms,
                            total_start,
                        ),
                    });
                }
                PreDetectDecision::Proceed => (phash_ms, pipeline),
            }
        };
        let (phash_ms, pipeline) = phash_ms;
        let prep_start = Instant::now();
        let prepared = pipeline.process(pipeline.input_from(crop))?;
        let preprocess_ms = prep_start.elapsed().as_secs_f64() * 1_000.0;
        if let Some(imgs) = images.as_deref_mut() {
            imgs.preprocessed = Some(prepared.clone());
        }

        // No hold gate on this path — equivalently, `hold_gate` with a
        // `max_skips` of 0, which is a no-op, so the call is simply omitted. A
        // preview frame is a still the operator re-runs after every pipeline
        // edit, so it must always show what detection really reads rather than a
        // replayed cache. `post_detect_gate` below still maintains the anchor, so
        // both paths keep the same state shape.

        // Stage 4a · detection (gate: no crops ⇒ feed empty text / NoText)
        let det_start = Instant::now();
        let crops = self.detector.detect(&prepared)?;
        let ocr_det_ms = det_start.elapsed().as_secs_f64() * 1_000.0;
        if let Some(imgs) = images {
            imgs.det_crops = crops.iter().map(|c| c.image.clone()).collect();
        }
        // Lines the raw-capture rules removed before recognition, read so the
        // preview can show *what* each rule took away.
        let mut diagnostic_lines: Vec<LineDiagnostic> = Vec::new();
        let mut filtered_any = false;
        // Line-appearance check, on the raw crop exactly as the live
        // preprocess task runs it.
        let (crops, appearance_rejection) = match roi.active_line_appearance() {
            Some(rule) => {
                let split = crate::line_appearance::split_by_appearance(
                    color_crop,
                    prepared.width(),
                    prepared.height(),
                    crops,
                    rule,
                );
                filtered_any |= !split.dropped.is_empty();
                let read = self.read_dropped(
                    split.dropped.iter().map(|(dropped, _)| &dropped.image),
                    keep_raw,
                )?;
                if keep_raw {
                    for ((dropped, miss), text) in split.dropped.iter().zip(&read) {
                        diagnostic_lines.push(LineDiagnostic::dropped_before_recognition(
                            text.text.clone(),
                            text.confidence,
                            dropped.bbox,
                            LineVerdict::LineAppearance { miss: Some(*miss) },
                        ));
                    }
                }
                let rejection = read
                    .into_iter()
                    .next()
                    .map(|r| (r.text, r.confidence, RejectReason::LineAppearance));
                (split.kept, rejection)
            }
            None => (crops, None),
        };
        // Speaker colour rule, on the raw crop exactly as the live preprocess
        // task runs it.
        let (crops, color_rejection) = match roi.speaker_line_color() {
            Some(rule) => {
                let split = crate::speaker_color::split_by_color(
                    color_crop,
                    prepared.width(),
                    prepared.height(),
                    crops,
                    rule,
                );
                filtered_any |= !split.dropped.is_empty();
                let read = self
                    .read_dropped(split.dropped.iter().map(|dropped| &dropped.image), keep_raw)?;
                if keep_raw {
                    for (dropped, text) in split.dropped.iter().zip(&read) {
                        diagnostic_lines.push(LineDiagnostic::dropped_before_recognition(
                            text.text.clone(),
                            text.confidence,
                            dropped.bbox,
                            LineVerdict::SpeakerColor,
                        ));
                    }
                }
                let rejection = read.into_iter().next().map(|r| (r.text, r.confidence));
                (split.kept, rejection)
            }
            None => (crops, None),
        };
        let color_rejection = color_rejection
            .map(|(text, confidence)| (text, confidence, RejectReason::SpeakerColor))
            .or(appearance_rejection);
        let color_reason = color_rejection.as_ref().map(|(_, _, r)| *r);
        let color_confidence = color_rejection.as_ref().map(|(_, c, _)| *c);
        let color_text = color_rejection.map(|(t, _, _)| t);
        if crops.is_empty() {
            self.stats
                .detection_empty
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let Some(state) = self.gate_state.get_mut(&roi.name) {
                state.clear_anchors();
            }
            self.last_rec.remove(&roi.name);
            let debounced = self.debounce_timed(roi, &[]);
            let verdict = quiet_verdict(
                &debounced,
                if filtered_any {
                    FrameVerdict::AllCropsFiltered
                } else {
                    FrameVerdict::NoTextDetected
                },
            );
            sort_diagnostics(&mut diagnostic_lines);
            return Ok(RecognizeOutcome {
                lines: debounced.lines,
                recognized_raw: Vec::new(),
                rejected_text: color_text,
                rejected_confidence: color_confidence,
                rejected_reason: color_reason,
                diagnostics: FrameDiagnostics {
                    verdict,
                    lines: diagnostic_lines,
                    recognition_replayed: false,
                },
                signal_evaluation,
                timings: PreviewTimings::recognition_skipped(
                    phash_ms,
                    preprocess_ms,
                    ocr_det_ms,
                    debounced.fsm_ms,
                    debounced.emission_ms,
                    total_start,
                ),
            });
        }

        // Stage 4b gate · crop signature (shared post_detect_gate). Skip
        // recognition if the detected text boxes + crop images match the
        // previous frame (static text over a moving background). Safe for
        // every ROI: its only failure mode is recognizing an extra frame,
        // never a missed line, since detection already ran.
        // Same anchor the live path installs, taken from the raw crop so the
        // two keep identical gate state even though the preview never holds.
        let hold = crate::gates::hold_anchor(crop, roi.signal_detection.as_ref());
        let sig_unchanged = {
            let state = self.gate_state.entry(roi.name.clone()).or_default();
            post_detect_gate(state, hold, &crops, &self.stats)
        };
        if sig_unchanged {
            let feed = self.last_rec.get(&roi.name).cloned();
            let (lines, fsm_ms, emission_ms, verdict) = match feed {
                Some(cached) => {
                    let debounced = self.debounce_timed(roi, &cached);
                    (
                        debounced.lines,
                        debounced.fsm_ms,
                        debounced.emission_ms,
                        debounced.verdict,
                    )
                }
                // The previous frame read these same boxes and every line was
                // rejected — that is the only way a signature is set without a
                // cached reading.
                None => (Vec::new(), 0.0, 0.0, FrameVerdict::AllLinesRejected),
            };
            let replayed_lines = if keep_raw {
                self.last_line_diagnostics
                    .get(&roi.name)
                    .cloned()
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            return Ok(RecognizeOutcome {
                lines,
                recognized_raw: Vec::new(),
                rejected_text: None,
                rejected_confidence: None,
                rejected_reason: None,
                diagnostics: FrameDiagnostics {
                    verdict,
                    lines: replayed_lines,
                    recognition_replayed: true,
                },
                signal_evaluation,
                timings: PreviewTimings::recognition_skipped(
                    phash_ms,
                    preprocess_ms,
                    ocr_det_ms,
                    fsm_ms,
                    emission_ms,
                    total_start,
                ),
            });
        }

        // Stage 4b · recognition
        let crop_refs: Vec<&DynamicImage> = crops.iter().map(|c| &c.image).collect();
        let rec_start = Instant::now();
        let texts = self.recognizer.recognize(&crop_refs).inspect_err(|_| {
            self.gate_state.remove(&roi.name);
            self.last_rec.remove(&roi.name);
            self.last_line_diagnostics.remove(&roi.name);
        })?;
        let ocr_rec_ms = rec_start.elapsed().as_secs_f64() * 1_000.0;
        let lines = join_crops(&crops, texts);
        // Raw recognition output, kept before any per-line gate / FSM / emission
        // so the dev preview can show what OCR read this frame.
        let recognized_raw = if keep_raw { lines.clone() } else { Vec::new() };

        // Stages 5 + 6 · speaker-prefix strip + per-line gates (shared helper)
        let filtered = filter_lines_by_gates(lines, &self.settings, roi, prepared.width());
        // A line removed by colour never reached the per-line gates; report it
        // when those gates rejected nothing themselves.
        let (rejected_text, rejected_confidence, rejected_reason) = match filtered.first_rejected()
        {
            Some(r) => (Some(r.text.clone()), Some(r.confidence), Some(r.reason)),
            None => (color_text, color_confidence, color_reason),
        };
        let mut kept = filtered.kept;
        if keep_raw {
            for rejected in &filtered.rejected {
                diagnostic_lines.push(LineDiagnostic::from_rejected(
                    rejected,
                    &self.settings,
                    prepared.width(),
                ));
            }
            diagnostic_lines.extend(kept.iter().map(LineDiagnostic::from_kept));
            sort_diagnostics(&mut diagnostic_lines);
            self.last_line_diagnostics
                .insert(roi.name.clone(), diagnostic_lines.clone());
        }

        // Detected but unreadable text does not prove disappearance. Drop the
        // replay cache without aging the debouncer; actual NoText still ages it.
        kept.retain(|line| !line.text.trim().is_empty());
        let debounced = if kept.is_empty() {
            self.last_rec.remove(&roi.name);
            Debounced {
                lines: Vec::new(),
                fsm_ms: 0.0,
                emission_ms: 0.0,
                verdict: FrameVerdict::AllLinesRejected,
            }
        } else {
            // Reading order is what makes the lines a sentence, on every path.
            // Run grouping and playback order are defined by what is above
            // what, and the joined path concatenates in slice order — so the
            // detector's raster emission order would become word order in the
            // emitted subtitle. Sorted after the gates so the rejected-line
            // sample still reports the first failure in the order the gates saw.
            sort_reading_order(&mut kept);
            self.last_rec.insert(roi.name.clone(), kept.clone());
            self.debounce_timed(roi, &kept)
        };

        let total_ms = total_start.elapsed().as_secs_f64() * 1_000.0;
        Ok(RecognizeOutcome {
            lines: debounced.lines,
            recognized_raw,
            rejected_text,
            rejected_confidence,
            rejected_reason,
            diagnostics: FrameDiagnostics {
                verdict: debounced.verdict,
                lines: diagnostic_lines,
                recognition_replayed: false,
            },
            signal_evaluation,
            timings: PreviewTimings::full(
                preprocess_ms,
                phash_ms,
                ocr_det_ms,
                ocr_rec_ms,
                debounced.fsm_ms,
                debounced.emission_ms,
                total_ms,
            ),
        })
    }

    /// Read lines a raw-capture rule removed, in one recognizer batch. The
    /// preview (`all`) reads every one; otherwise only the first, which is all
    /// the `rejected_text` sample needs.
    fn read_dropped<'img>(
        &self,
        dropped: impl Iterator<Item = &'img DynamicImage>,
        all: bool,
    ) -> Result<Vec<crate::engine::RecognizedText>, OcrError> {
        let wanted: Vec<&DynamicImage> = dropped.take(if all { usize::MAX } else { 1 }).collect();
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        self.recognizer.recognize(&wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    mod diagnostics;
    mod recognition_dropout;
    use crate::engine::RecognizedText;
    use crate::mocks::{MockDetector, MockRecognizer};
    use crate::types::OcrTextLine;
    use gr_core::{RoiGeometry, RoiRect, SubtitleDetectionConfig};
    use image::{Rgba, RgbaImage};

    fn white_image() -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 32, Rgba([255, 255, 255, 255])))
    }

    fn black_image() -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 32, Rgba([0, 0, 0, 255])))
    }

    /// A "substantially changed" frame that is NOT black — the default
    /// black-frame gate turns pure-black frames into NoText, so tests that
    /// just need a changed frame use this instead.
    fn grey_image() -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 32, Rgba([90, 90, 90, 255])))
    }

    fn simple_roi(name: &str) -> RoiPreset {
        RoiPreset {
            name: name.to_owned(),
            rect: RoiRect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            geometry: RoiGeometry::default(),
            preprocessing: vec![],
            signal_detection: None,
            center_line_filter: None,
            line_appearance: None,
            strip_speaker_prefix: false,
            multi_line: None,
            speaker_label: None,
        }
    }

    fn pipeline_for_lines(lines: Vec<OcrTextLine>) -> OcrPipeline {
        let texts = lines
            .iter()
            .map(|l| RecognizedText {
                text: l.text.clone(),
                confidence: l.confidence,
            })
            .collect();
        OcrPipeline::new(
            Box::new(MockDetector::with_crop_count(lines.len())),
            Box::new(MockRecognizer::new(texts)),
            PipelineSettings {
                capture_interval_ms: 500,
                confidence_threshold: 0.5,
                min_text_length: 2,
                emission_similarity: 0.85,
                // These tests assert the two-frame confirm behavior (Candidate →
                // Active on the second matching frame), so pin stable_frames = 1.
                stable_frames: 1,
                ..PipelineSettings::default()
            },
        )
    }

    /// Recognizer that returns canned texts and counts how many times
    /// `recognize` is called, so tests can assert recognition was skipped.
    #[derive(Debug)]
    struct CountingRecognizer {
        texts: Vec<RecognizedText>,
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl crate::engine::TextRecognizer for CountingRecognizer {
        fn recognize(&self, _crops: &[&DynamicImage]) -> Result<Vec<RecognizedText>, OcrError> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(self.texts.clone())
        }
        fn is_loaded(&self) -> bool {
            true
        }
    }

    fn pipeline_counting(
        text: &str,
        stable_frames: u8,
    ) -> (OcrPipeline, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let rec = CountingRecognizer {
            texts: vec![RecognizedText {
                text: text.to_owned(),
                confidence: 0.9,
            }],
            calls: std::sync::Arc::clone(&calls),
        };
        let p = OcrPipeline::new(
            Box::new(MockDetector::with_crop_count(1)),
            Box::new(rec),
            PipelineSettings {
                capture_interval_ms: 250,
                confidence_threshold: 0.5,
                min_text_length: 2,
                emission_similarity: 0.85,
                stable_frames,
                ..PipelineSettings::default()
            },
        );
        (p, calls)
    }

    /// Detector that returns one dummy crop and counts how many times `detect`
    /// is called, so tests can assert detection was skipped / re-run.
    #[derive(Debug)]
    struct CountingDetector {
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl crate::engine::TextDetector for CountingDetector {
        fn detect(
            &self,
            _img: &DynamicImage,
        ) -> Result<Vec<crate::engine::DetectedCrop>, OcrError> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(vec![crate::engine::DetectedCrop {
                image: DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 255]))),
                bbox: [0.0, 0.0, 0.0, 0.0],
            }])
        }
        fn is_loaded(&self) -> bool {
            true
        }
    }

    /// Pipeline with a counting detector + canned recognizer, `stable_frames = 0`
    /// (emit on first detection).
    fn pipeline_counting_detector(
        text: &str,
    ) -> (OcrPipeline, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let det = CountingDetector {
            calls: std::sync::Arc::clone(&calls),
        };
        let p = OcrPipeline::new(
            Box::new(det),
            Box::new(MockRecognizer::new(vec![RecognizedText {
                text: text.to_owned(),
                confidence: 0.9,
            }])),
            PipelineSettings {
                capture_interval_ms: 250,
                confidence_threshold: 0.5,
                min_text_length: 2,
                emission_similarity: 0.85,
                stable_frames: 0,
                ..PipelineSettings::default()
            },
        );
        (p, calls)
    }

    fn white_signal_roi(name: &str) -> RoiPreset {
        let mut roi = simple_roi(name);
        roi.signal_detection = Some(SubtitleDetectionConfig {
            signals: vec![gr_core::SubtitleSignal::new([255, 255, 255], 5)],
            combinator: gr_core::SignalCombinator::Any,
            min_signal_pixels: 10,
            ..SubtitleDetectionConfig::default()
        });
        roi
    }

    /// Emitted texts, in order — `recognize_one` returns one entry per
    /// emission (several only for a multi-line ROI).
    fn texts(emitted: &[OcrTextLine]) -> Vec<&str> {
        emitted.iter().map(|l| l.text.as_str()).collect()
    }

    /// `simple_roi` with per-line tracking on, at its shipped defaults.
    fn multi_line_roi(name: &str) -> RoiPreset {
        RoiPreset {
            multi_line: Some(gr_core::MultiLineTracking::default()),
            speaker_label: None,
            ..simple_roi(name)
        }
    }

    #[test]
    fn signal_reappearing_subtitle_is_redetected() {
        let (mut p, calls) = pipeline_counting_detector("hello world");
        let roi = white_signal_roi("a");
        assert!(!p.recognize_one(&roi, &white_image()).unwrap().is_empty());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Subtitle disappears (below the presence floor): NoText, no detection.
        assert!(p.recognize_one(&roi, &black_image()).unwrap().is_empty());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        // The SAME frame as #1 reappears — detection always runs now (no
        // heuristic skip gate), so it's re-detected.
        let _ = p.recognize_one(&roi, &white_image()).unwrap();
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "a reappearing subtitle must always be re-detected"
        );
    }

    #[test]
    fn stable_frames_zero_emits_on_first_frame() {
        let (mut p, _calls) = pipeline_counting("hello world", 0);
        let roi = simple_roi("a");
        let out = p.recognize_one(&roi, &white_image()).unwrap();
        assert_eq!(texts(&out), ["hello world"]);
    }

    #[test]
    fn crop_signature_match_skips_recognition() {
        let (mut p, calls) = pipeline_counting("hello world", 0);
        let roi = simple_roi("a");
        // Frame 1 (white): different image ⇒ pHash changes, detection + recognition run.
        assert!(!p.recognize_one(&roi, &white_image()).unwrap().is_empty());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Frame 2 (grey): pHash changes (moving background) but the detector
        // returns identical crops ⇒ crop signature matches ⇒ recognition skipped.
        let _ = p.recognize_one(&roi, &grey_image()).unwrap();
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "recognition must be skipped when the crop signature is unchanged"
        );
    }

    #[test]
    fn signal_mask_failure_after_emit_is_none() {
        // After an emit, a frame that fails the signal mask feeds empty text
        // (NoText) into the FSM: no crash, no re-emit.
        let (mut p, _calls) = pipeline_counting("hello world", 0);
        let mut roi = simple_roi("a");
        assert!(!p.recognize_one(&roi, &white_image()).unwrap().is_empty());
        roi.signal_detection = Some(SubtitleDetectionConfig {
            signals: vec![gr_core::SubtitleSignal::new([255, 255, 255], 0)],
            combinator: gr_core::SignalCombinator::Any,
            min_signal_pixels: 1,
            ..SubtitleDetectionConfig::default()
        });
        // A black frame has no white signal pixels ⇒ signal mask fails ⇒ NoText.
        assert!(p.recognize_one(&roi, &black_image()).unwrap().is_empty());
    }

    #[test]
    fn engine_not_loaded_propagates() {
        let mut p = OcrPipeline::new(
            Box::new(MockDetector::unloaded()),
            Box::new(MockRecognizer::unloaded()),
            PipelineSettings {
                capture_interval_ms: 500,
                confidence_threshold: 0.5,
                min_text_length: 2,
                emission_similarity: 0.85,
                // These tests assert the two-frame confirm behavior (Candidate →
                // Active on the second matching frame), so pin stable_frames = 1.
                stable_frames: 1,
                ..PipelineSettings::default()
            },
        );
        let roi = simple_roi("a");
        assert!(matches!(
            p.recognize_one(&roi, &white_image()),
            Err(OcrError::EngineNotLoaded)
        ));
    }

    #[test]
    fn signal_mask_drops_below_threshold() {
        let mut p = pipeline_for_lines(vec![OcrTextLine::new("hi", 0.9)]);
        let mut roi = simple_roi("a");
        roi.signal_detection = Some(SubtitleDetectionConfig {
            signals: vec![gr_core::SubtitleSignal::new([255, 255, 255], 0)],
            combinator: gr_core::SignalCombinator::Any,
            min_signal_pixels: 1,
            ..SubtitleDetectionConfig::default()
        });
        let out = p.recognize_one(&roi, &black_image()).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn min_text_length_drops_short_lines() {
        let mut p = pipeline_for_lines(vec![OcrTextLine::new("x", 0.99)]);
        let roi = simple_roi("a");
        let out = p.recognize_one(&roi, &white_image()).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn confidence_threshold_drops_low_confidence() {
        let mut p = pipeline_for_lines(vec![OcrTextLine::new("hello world", 0.1)]);
        let roi = simple_roi("a");
        let out = p.recognize_one(&roi, &white_image()).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn strip_speaker_prefix_removes_name_part() {
        let mut p = pipeline_for_lines(vec![OcrTextLine::new("Geralt: hello world", 0.9)]);
        let mut roi = simple_roi("a");
        roi.strip_speaker_prefix = true;
        // First call: FSM moves to Candidate, returns None.
        assert!(p.recognize_one(&roi, &white_image()).unwrap().is_empty());
        // Second call with a substantially changed frame: FSM emits. The
        // emitted line has the "Geralt: " prefix stripped.
        let out = p.recognize_one(&roi, &grey_image()).unwrap();
        assert_eq!(texts(&out), ["hello world"]);
    }

    #[test]
    fn detection_empty_drops_frame() {
        // Detector returns no crops → the pre-inference gate drops the frame
        // (no error, no emission).
        let mut p = pipeline_for_lines(vec![]);
        let roi = simple_roi("a");
        assert!(p.recognize_one(&roi, &white_image()).unwrap().is_empty());
    }

    #[test]
    fn debouncer_emits_once_for_stable_text() {
        // This is the exact Stage 7 + 8 logic the async provider inference task
        // runs, so proving it here proves the live path debounces.
        let mut d = SubtitleDebouncer::new(0.85, 1, false);
        // Frame 1: FSM Idle → Candidate, no emit.
        assert!(d.decide("roi", "hello world", 0.9).is_none());
        // Frame 2: stable → Active, emits once.
        let emitted = d.decide("roi", "hello world", 0.9);
        assert_eq!(emitted.map(|l| l.text), Some("hello world".to_owned()));
        // Frame 3: same text, already active → no re-emit.
        assert!(d.decide("roi", "hello world", 0.9).is_none());
    }

    #[test]
    fn recognize_one_with_timings_records_each_stage() {
        let mut p = pipeline_for_lines(vec![OcrTextLine::new("hello world", 0.9)]);
        let roi = simple_roi("a");
        // Prime the FSM with a different frame so the next call actually
        // emits (and therefore reports non-zero timings).
        let _ = p.recognize_one(&roi, &white_image()).unwrap();
        let outcome = p
            .recognize_one_with_timings(&roi, &grey_image(), None)
            .unwrap();
        assert!(
            !outcome.lines.is_empty(),
            "expected emission on second frame"
        );
        assert!(outcome.timings.total_ms >= 0.0);
        assert!(outcome.timings.engine_ms >= 0.0);
    }

    /// A ROI showing one sentence the game wrapped over two lines. The preview
    /// must report **one** utterance — this is what the pack will be asked for.
    #[test]
    fn wrapped_pair_previews_as_one_utterance() {
        let mut p = pipeline_for_lines(vec![
            OcrTextLine::new(
                "Nie, nie! Pomylilem sie, kolego... bardzo sie pomylilem, prosze,",
                0.9,
            ),
            OcrTextLine::new("pomoz mi!", 0.9),
        ]);
        let out = p
            .recognize_one(&multi_line_roi("a"), &white_image())
            .unwrap();
        assert_eq!(
            texts(&out),
            ["Nie, nie! Pomylilem sie, kolego... bardzo sie pomylilem, prosze, pomoz mi!"]
        );
    }

    /// Regression: a preview frame is a still, not a stream. The operator
    /// re-runs the preview after every pipeline edit and clicks `Czytaj OCR`
    /// repeatedly, so carrying tracker state (or the 2 s emission ring) between
    /// calls made the reported utterance count depend on how often they had
    /// clicked — which surfaced as the editor miscounting a wrapped line.
    #[test]
    fn preview_reports_the_same_utterances_however_often_it_runs() {
        let mut p = pipeline_for_lines(vec![
            OcrTextLine::new("Pierwsza polowa dlugiego zdania,", 0.9),
            OcrTextLine::new("ktore gra zlamala na dwie linie.", 0.9),
        ]);
        let roi = multi_line_roi("a");
        let first = p.recognize_one(&roi, &white_image()).unwrap();
        assert_eq!(first.len(), 1, "the wrapped pair is one utterance");
        for call in 2..=5 {
            let again = p.recognize_one(&roi, &white_image()).unwrap();
            assert_eq!(texts(&again), texts(&first), "call {call} disagreed");
        }
    }

    /// Two speakers on screen at once preview as **one** run carrying both
    /// lines. The preview deliberately stops there: whether that run is one
    /// utterance or two is a question only the voice pack can answer
    /// (`gr_core::segment_lines`), and the editor has no pack loaded.
    #[test]
    fn two_speakers_preview_as_one_run_the_pack_will_split() {
        // Detector order is bottom-up here, so this also pins that the preview
        // sorts into reading order before grouping.
        let mut p = pipeline_for_lines(vec![
            OcrTextLine::new("Wszystko w porzadku?", 0.9),
            OcrTextLine::new("Prosze, no! Prosze, niech ktos okaze hojnosc.", 0.9),
        ]);
        let out = p
            .recognize_one(&multi_line_roi("a"), &white_image())
            .unwrap();
        // One contiguous run: the pack decides whether it is one utterance or
        // two (`gr_core::segment_lines`), which the preview cannot know.
        assert_eq!(out.len(), 1);
        assert!(out[0].text.starts_with("Wszystko w porzadku?"));
    }
}
