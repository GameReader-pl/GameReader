# AGENTS.md

Our own OCR pipeline: detect text regions with DB, recognize each one with CTC, over PaddleOCR's PP-OCR model family, in RapidOCR's architecture. It replaces the `ocr-rs` crate that `gr-ocr` used to call.

Both halves of what usually gets hardcoded are swappable:

- **Inference** goes through the `InferenceBackend` trait. The MNN implementation lives behind the `mnn` feature; every other module is backend-agnostic and unit-tested against `MockBackend`, so `cargo test -p gr-ocr-engine` passes without building MNN at all.
- **Tuning lives in Rust**, in `manifest.rs`'s `Default` impls, next to the measurement or published source that justifies each value. Nothing is read from disk: a model set is exactly `det.mnn` + `rec.mnn` + `keys.txt`.

## File layout

`src/lib.rs` is the module map only — no code lives there.

- `src/error.rs` — `EngineError` / `EngineResult`. Hand-written `Display`, no `thiserror`.
- `src/tensor.rs` — `Shape` (`Copy`, so it can be a bucket key) and `TensorView`. Defined here rather than re-exported from `gr-ocr-mnn` so the crate compiles with `mnn` off.
- `src/backend.rs` — the `InferenceBackend` and `BackendFactory` traits, plus `MockBackend`.
- `src/backend_mnn.rs` — the only file that knows MNN exists (`mnn` feature).
- `src/manifest.rs` — `ModelManifest`, `DetSpec`, `RecSpec`: the engine's tuning, in code. `ModelManifest::for_dir` just points the built-in configuration at a weights directory and checks the three files exist.
- `src/charset.rs` — the CTC label table, stored flattened (one `String` plus an offset table). A `Vec<String>` over the full 18,708-entry multilingual dictionary costs roughly 1 MB and 18,708 allocations to hold ~56 KB of text; the shipped Polish and English set is 142 entries.
- `src/normalize.rs` — pixel-type probing and the cached-LUT normalize + HWC→planar writer both stages share. Two model channels reading the same source channel through the same table produce identical planes, so the second is a memcpy — which is the whole grayscale recognition path.
- `src/det_preprocess.rs` — resize planning, then `normalize` straight into the backend's tensor.
- `src/det_postprocess.rs` — DB: threshold → flood fill → scored quads.
- `src/boxes.rs` — `HullScratch` (convex hull + minimum-area rectangle over reusable buffers) and Vatti unclip. Detection fits a rectangle twice per component, so the buffers live on the caller.
- `src/crop.rs` — cutting a quad out of the source frame. Axis-aligned quads (every subtitle in practice) take a memcpy per row; `DynamicImage::crop_imm` is deliberately not used, because `SubImage::to_image` copies pixel by pixel.
- `src/rec_preprocess.rs` — width/batch bucketing and tensor packing, over the same `normalize` writer.
- `src/ctc.rs` — greedy CTC decode.
- `src/crossed_l.rs` — restores an `ł` the model scored just behind `t` (see "Crossed l read as t").
- `src/detector.rs` / `src/recognizer.rs` — the two stages.
- `src/engine.rs` — `OcrEngine`, which composes them.
- `tests/engine_e2e.rs` — end-to-end against the real weights and the real benchmark frames (`mnn` feature; skips when models are absent).
- `tests/recognition_schedule.rs` — compares repeated and reordered recognition against a fresh recognizer on the same detected crops from all four games, including exact text/confidence and Mafia 2's two-line confidence regression.
- `examples/engine_bench.rs` — latency, RSS, and CER in the same units as `gr-ocr`'s `ocr_bench`. `--models <dir>` alternates two model sets with one binary, and `--dump-lines` prints per-line bbox/det-score/confidence/text from the final timed iteration (no extra inference), and `--baseline <path>` is required when `--record` uses `--models` so an alternate set cannot overwrite the shipped baseline.

## The `InferenceBackend` contract

```rust
fn infer(
    &mut self,
    shape: Shape,
    fill: &mut dyn FnMut(&mut [f32]) -> EngineResult<()>,
) -> EngineResult<TensorView<'_>>;
```

The single-call shape is deliberate. A `run(&[f32])` signature would force the caller to build an input vector that the backend then copies into its own tensor. Instead the backend hands its tensor buffer to `fill`, and preprocessing writes normalized values straight into it — genuinely zero-copy on MNN when the input is plain NCHW on the host.

**Implementations must not allocate per call for a shape they have already seen.** That is the property the whole crate is built around.

## Bucketing, and why the tables are small

MNN grows a session's arena to the largest shape it has seen and never gives it back (see `crates/gr-ocr-mnn/AGENTS.md`). The pipeline therefore only ever asks a backend for shapes drawn from `width_buckets x batch_buckets`, so the working set is bounded by the manifest rather than by the input stream. `recognizer::tests::every_shape_the_backend_sees_comes_from_the_bucket_tables` pins this.

Nothing is pre-allocated. `OcrEngine::load` opens both stages with an empty shape list and lets them grow on first use, because instantiating the whole cross-product is far more expensive than the shapes a real ROI visits — pre-creating all 24 recognition buckets cost **650 MB** of RSS against the ~83 MB a subtitle stream actually needs, since every session carries its own arena.

## Measured defaults

### Recognition execution order

The recognizer remembers the last successful input shape and starts the next
call with a batch of that same shape, when present. The single MNN session can
then run it without resizing. For repeated two-line frames with different width
buckets, this removes one of two resizes per frame; decoded results are scattered
back to the original crop indices. Bucket selection, pixels, thresholds, model
weights, inference count, and the production four-thread budget are unchanged.

The remembered key includes the batch extent and height as well as width. An
inference error clears it because the backend may have changed shape before
failing. `src/recognizer_schedule_tests.rs` covers scheduling, output placement,
configuration changes, and recovery. Do not replace this with one resident
session per shape: that restores the arena growth this optimization avoids.

An instrumented four-thread release run measured recognition resize work falling
from roughly 1.0 ms to 0.55 ms on the four corpus frames with distinct line
widths. Single-line frames and frames whose lines share a width bucket already
avoid this work. Most remaining time is MNN inference, so this is a small saving,
not a way to erase the cost of recognizing wider lines. Eight interleaved A/B
pairs over all eight frames averaged 42.73 → 42.12 ms end to end (1.4%); per-run
noise was larger than this, so the avoided resize is the stronger evidence.
CER remained 0.0094 with the checked-in ground truth.

### CTC search

CTC's max reduction is followed by a vectorizable search in 16-class blocks.
The search reduces equality comparisons with bitwise boolean OR, then searches
only the matching block for the first index. Keep that reduction non-short-
circuiting: replacing it with `any` or a scalar `position` over the entire row
restores per-class branches. It retains first-index tie breaking, NaN handling,
and the empty/all-NaN sentinel. Boundary, non-finite, and model-sized randomized
oracle tests cover the search. This is exact decoding, not a confidence cutoff.

A synthetic 200-row argmax benchmark (mixed early/late winners) fell from
roughly 0.52 ms to 0.28 ms with this search. That run predates the shipped
charset and used 10,720 classes. The shipped recogniser now emits 144,
so the absolute numbers describe the historical run. It is a decoder
microbenchmark, not a 2× OCR speedup. A subsequent six-pair full-pipeline run
with both code optimizations was inconclusive (43.00 → 43.33 ms means, individual
runs spanning about 40–49 ms); do not claim a reliable end-to-end percentage from
those samples. All pairs retained CER 0.0094. Most work remains in MNN kernels.

### Crossed l read as t

PP-OCRv6 small reads `ł` as `t` in some game fonts (The Long Dark, Kona II:
`znikło` → `znikto`, `chłodnej` → `chtodnej`) with `t` at 0.97 or more. Crop
padding, scaling, inversion, grayscale and sharpening do not change that, and the
unsliced model does the same, so presets cannot fix it. The runner-up does tell
them apart, so `crossed_l.rs` emits `ł` when `p(ł)/p(t) >= 0.002` on the emitting
timestep. A `t` touching an `ł` is left alone: Polish has no `łł`, and the
neighbour leaks probability into real `t`s (`żółty`, `światło`). Line confidence
stays the winning class's probability.

Measured with ONNX Runtime on the original weights, on short Polish and English
lines rendered in 199 installed fonts (two text sets combined):

| Ratio | `ł`→`t` misreads repaired (of 859) | Real `t`s broken (of 31,023) |
| --- | --- | --- |
| 0.01 | 401 | 6 |
| 0.003 | 449 | 18 |
| **0.002** | **472** | **29** |
| 0.001 | 501 | 51 |

No English `t` broke at any of these. The broken ones are mostly in Palatino
Italic and Gabriola; what stays misread is mostly handwriting fonts and Consolas
Italic, where the model gives `ł` no usable probability. The real-game crops in
`tests/fixtures/polish-crossed-l-*.png` guard the rule through MNN.

### Polish and English output head (shipped)

The full PP-OCRv6 small dictionary has 18,708 entries. The shipped recogniser
keeps **142 dictionary entries / 144 CTC classes**, including printable ASCII,
both cases of every Polish diacritic, and common subtitle punctuation, currency
signs, and symbols. The two extra classes are the CTC blank and appended space.
The canonical keep list follows the original dictionary order. The installed
LoreSpeak dictionary (836 entries, 772 unique) was used as a coverage reference.
The seven additions to the previous slice cover plus/minus, prime and double
prime, and the four arrow directions. The original weights do not have a
class for the Polish opening double quotation mark.

The previous all-Latin slice had 671 dictionary entries. It followed the initial
performance work that reduced peak RSS from roughly 117 MB on the full set to
81 MB with the sliced recogniser and MNN 3.6.2. The committed four-game baseline
records the current measurements. The English contractions fixture and the real
Polish frames cover the shipped model output. On Windows, the 142-entry set
matched the 671-entry set on all 20 Polish and English comparison lines.
The recogniser shrank from 6.25 MB to 6.12 MB. Four interleaved pairs on the
KPI corpus showed comparable latency and the same CER of 0.0094. The detector
weights are unchanged.

### Regenerating the model set

`bin/convert-ocr-models.ps1` builds `MNNConvert` from the pinned `modules/MNN`
and downloads the tier's ONNX into a cache keyed by the Hugging Face repository,
then stages the conversion, validates the model/dictionary pairing with a real
recognition smoke test, and publishes `det.mnn` + `rec.mnn` + `keys.txt`
together. A failed run leaves the previous set untouched. The converter cache is
stamped with the MNN git revision, so moving the submodule rebuilds it.
Conversions must not run concurrently against one working directory; the script
gives each invocation its own stage.

- Default (shipped): slices the recogniser to `bin/ocr-latin-keep.txt` and
  converts the Polish and English set. The canonical keep list is separate from the generated
  `keys.txt`, so `-FullCharset` followed by a default run is safe.
- `-FullCharset`: converts the full multilingual recogniser (developer use; the
  app does not bundle it).
- `-KeepSet <file>`: slices to a custom keep list; the coverage gate still
  requires printable ASCII, Polish letters, and all `tweaks/` corpus characters
  present in the original dictionary.
- `-Tier`, `-Precision`, `-AlsoConvert`, `-OutDir`, `-RebuildConverter` keep
  their previous meanings. Slicing and ONNX validation require Python with
  `onnx` and `numpy`.

### Tuning history

Every non-obvious default is a measurement, not a guess. **Measure across every
game under `tweaks/`, never one.** The corpus is currently `tweaks/gta3de`,
`tweaks/broken-sword-shadow-of-the-templars-reforged`,
`tweaks/call-of-duty-2`, and `tweaks/mafia-2`; `bun run kpi:ocr` runs all four at
the production four-thread budget and the baseline
records which, so a corpus change fails the gate instead of being compared.

| Default | Value | Why |
| --- | --- | --- |
| `limit_type` | `max` | PaddleOCR and RapidOCR default to `min`, which *upscales* a wide subtitle strip — 1104x223 at `min`/736 becomes 3648x736. |
| `limit_side_len` | 960 | Sweep over broken-sword + call-of-duty-2: 480 → 0.242, **640 → 0.163**, 736 → 0.163, **960 → 0.030**, 1280 → 0.036, 1600 → 0.036. Shallow and non-monotonic past 960, so 960 is the knee. Costs ~7 ms and, per ROI, +1 MB (broken-sword) to +54 MB (gta3de). |
| `width_buckets` | `[160, 240, 320, 480, 640, 960, 1280, 1600]` | The last entry is an **aspect cap**: wider crops are squeezed into it. Mafia 2's 1565×39 first line needs about 1926 px at recognition height 48; the 960 cap yields confidence 0.4004, while 1600 yields 0.9777. Keeping 1280 in the ladder preserves broken-sword's diacritics. Four-game CER: 0.0872 → 0.0094. |
| `batch_buckets` | `[1]` | Batching two lines saved ~1 ms and cost ~11 MB. |
| `thresh` / `box_thresh` / `unclip_ratio` | 0.2 / 0.45 / 1.4 | Read verbatim from `PP-OCRv6_small_det_onnx`'s published `inference.yml`. RapidOCR and `ocr-rs` still carry pre-v6 values (0.3 / 0.5 / 1.5–1.6) and apply them to v6 weights regardless — which is where the engine this replaces lost its accuracy. Re-swept over all three games at the new geometry: `thresh` is flat from 0.10 to 0.30 (0.0103–0.0121), so the published value stands. |
| weights | fp16 | Storage: same CER as fp32 at lower RSS. Arithmetic: `--precision low/normal/high` all read CER 0.0144 at the tuned geometry, so fp16 compute costs nothing either. |

### How 640 shipped, and what it cost

Both geometry defaults were originally measured on `tweaks/gta3de` alone — two
frames, one font, one size. That corpus reads **CER 0.000 at either setting**, so
it could not distinguish them and the cheaper one won. It stayed invisible
because the failure is proportional to ROI size and glyph thinness, and gta3de
has neither problem: its lines are squashed ~1.9x by the width cap and still
decode perfectly.

On the two games added later the same defaults read **CER 0.163**, losing whole
words (`O latarnię…` → the `O` gone), scrambling line order, and eating
diacritics off `ę` and `ł` (`ochronił`→`ochronit`, `ruszać`→`uszać`,
`Towarzyszu`→`Towarzyzu`). Together the two changes take the three-game corpus
from **0.0742 to 0.0066**, ~11x, at 23.6 → 32.3 ms.

Adding a game is therefore not optional housekeeping. A default that is free on
your corpus and ruinous on the next one looks exactly like a good default.

**int8 detection is broken.** An 8-bit weight-quantised PP-OCRv6 detector produces garbage under MNN 3.6.1 — CER 1.000, symmetric and asymmetric alike — and only *looks* fast because it detects almost nothing. The int8 *recognizer* is fine (CER 0.000) and saves ~20 MB, but costs ~8 ms. `bin/convert-ocr-models.ps1` therefore does not emit int8 by default.

**Thread count is not monotonic.** On an 8-core x86 box, latency and RSS are bimodal in `num_thread`: 5/7/8/10/16 land in a fast, small regime and 2/4/6/12 in a slow, large one, reproducibly. Production keeps four threads to leave CPU headroom for the game; lower isolated OCR latency is not sufficient reason to increase the worker count.

## A note on the numbers below

Everything in this section was measured on `tweaks/gta3de` only, and through a
join that sorted lines into reading order. Production did **not** sort on the
joined path until recently (`sort_reading_order` was gated on
`roi.multi_line.is_some()`, and gta3de's preset sets no `multi_line`), so the
recorded CER was taken through a code path the live session did not take. Both
benchmarks sorted; only production did not. Treat the CER column here as a
lower bound on what shipped, and re-measure across the whole corpus rather than
extending this table.

## Results against the engine this replaces

Same frames, same units as `gr-ocr`'s `ocr_bench`, and — importantly — **the same weights**: the `ocr-rs` set in `resources/ocr-models/` is also PP-OCRv6 small fp16 (byte-identical charset, model files within 0.06%). So this is an engine comparison, not a model upgrade. The table predates the shipped Latin head: it compares engines on the full PP-OCRv6 weights. The current shipped set is the Polish and English slice on MNN 3.6.2; the KPI gate holds its current numbers.

| | mean | p95 | peak RSS | CER |
| --- | --- | --- | --- | --- |
| `ocr-rs`, production defaults | 54.26 ms | 61.32 ms | 85.8 MB | 0.0120 |
| `ocr-rs`, best of 109 swept configs | 40.22 ms | 44.54 ms | 88.0 MB | 0.0120 |
| **this crate, shipped defaults** | **23.78 ms** | **32.67 ms** | **82.2 MB** | **0.0000** |

Latency here is noisy — single runs of any build scatter across 22-28 ms — so a
~2 ms change can only be read from **interleaved A/B runs of two binaries**, not
from before/after runs taken minutes apart. Measured that way, the preprocessing,
CTC, crop and hull work is worth **26.29 ms -> 24.46 ms** (6.9%, winning 9 of 10
pairs). Peak RSS dropped 82.8 -> 82.2 MB from flattening the charset; that change
buys memory only, model load is unchanged (~19 ms then) because 18,708
allocations are nothing beside loading the weights. CER is 0.0000 throughout.

Reproduce with:

```sh
cargo run --release -p gr-ocr-engine --features mnn --example engine_bench -- --threads 8 --precision low
```

## KPI regression gate

`kpi/baseline.json` is committed and holds the current four-game, four-thread measurements plus a CPU fingerprint. It also records the model directory and recogniser label count, so checking a different model set fails instead of comparing it. Check against it with `bun run kpi:ocr`; re-record with `bun run kpi:ocr:record` after a deliberate, understood change, and commit the result. Historical tables above describe their stated configurations, not the current baseline.

- **CER is enforced everywhere** — it is deterministic and machine-independent. Tolerance +0.005 absolute.
- **Latency and RSS are enforced only when the CPU fingerprint matches** the recorded one, and reported-but-skipped otherwise. They are properties of the box as much as of the code, and failing a contributor's build for owning a different CPU would train people to ignore the gate. Tolerances +7% latency, +5% RSS.
- Recording forces at least 80 iterations / 20 warmup: a baseline built from a noisy sample either bakes in slack or causes false failures for everyone afterwards.

It is deliberately **not** wired into `bin/rust-quality-gate.ps1`, which today only lints and would otherwise grow a multi-minute release build plus real inference.


## The detection confidence gate

There is exactly one score gate, `DetSpec::box_thresh`, applied inside
`DetPostprocess::extract`. Anything that survives it goes to the recognizer.

There used to be a second, `min_det_confidence`, re-filtering the survivors in
`Detector::detect`. It was removed: both floors read the *same* number — the
score `score_quad` computes on the pre-unclip quad — so a box that cleared
`box_thresh` had already cleared any equal floor, and the two shipped at the same
0.45. It could therefore only ever do something by being **stricter**, which is
exactly what must not happen here.

DB's score is the **mean probability over the box's rect**, which includes the
low-probability gaps between glyphs and words. It is not "how sure am I this is
text". On `tweaks/gta3de` the two correctly detected subtitle lines score:

```
0.6630  Weź limuzynę, ale przyprowadź ją z powrotem w jednym
0.8816  kawałku, zrozumiano?
```

An intuitive-sounding 0.80 floor deletes the first line and takes CER from 0.000
to roughly 0.7. That is precisely why PP-OCRv6 publishes `box_thresh: 0.45`
rather than something stricter, and why a second product-level floor on top of it
was a trap rather than a knob.

**If subtitle words are still being missed, check the geometry before the
gates.** Measured across all three games, the two settings that actually deleted
text were `limit_side_len` and the top of `width_buckets` — not any score floor.
Sweep those first (`--limit`, `--max-width`), because a score gate can only drop
a box the detector found, while geometry decides whether it is found at all and
whether the recognizer gets enough pixels to read it.

After that, `box_thresh` is the only gate left on the score. Lower it and
re-measure; the cost of going too low is junk components reaching the
recognizer, which is the expensive half. The other things that drop text are
`thresh` (0.2, pixel-level binarization — swept flat, see above),
`min_box_side` (3.0), and `unclip_ratio` (1.4, too tight clips glyph extents).

**Before any of that, check the ROI is not clipping the text.** A detected box
that touches the ROI edge is the tell: `tweaks/broken-sword-…` shipped a preset
whose right edge fell 7 px inside the last glyph, so the recognizer received a
`ę` with its ogonek sliced off and correctly read `e`. It looks exactly like a
model or threshold problem and no amount of sweeping fixes it — widening the
preset rect does, instantly. Diacritics that hang below or beyond the glyph box
(`ę`, `ą`, `ł`) are what fail first, so a Polish or Czech corpus catches this long
before an English one would.

Note there is **no** engine-level confidence floor. `RecSpec::min_score` used to
be documented here as the better is-this-text signal; it was declared, defaulted
to 0.3, and read by nothing. The single per-line confidence gate is
`gr-ocr`'s `confidence_threshold` (`gr_core::OcrSettings`, default 0.85), applied
in `line_filter.rs`. Wiring a second floor in the engine would repeat the
`min_det_confidence` mistake above one stage later.

## Logging

`tracing::info!` once on engine load (family, tier, label count). `debug!` for a dropped degenerate crop. Nothing logs per frame — that is the hot path. `RUST_LOG=gr_ocr_engine=debug`.

## Adding a new inference backend

1. Add `src/backend_<name>.rs` implementing `InferenceBackend` and a factory implementing `BackendFactory`.
2. Gate it behind a Cargo feature and re-export both from `lib.rs`.
3. Honour the no-allocation-per-call rule, and make `supports_shape` truthful — the pipeline relies on it to fail loudly rather than silently reshape.
4. Nothing else in the crate should need to change. If it does, the abstraction leaked.

## Adding a new model family

1. Read the published `inference.yml` for the real normalization, thresholds, and dynamic shape ranges — do not copy them from another port.
2. Extend `bin/convert-ocr-models.ps1` to fetch and convert it, including the charset coverage gate.
3. Express the differences as fields in `manifest.rs`, each with a default that preserves current behaviour and a comment citing where the value came from.
4. Re-measure the table above; the defaults are dataset-derived, not universal.
