# AGENTS.md

Safe Rust bindings for [MNN](https://github.com/alibaba/MNN)'s CPU inference path, shaped for the one access pattern OCR needs: a small, fixed set of input shapes, each pinned to its own session, run over and over.

This crate knows nothing about OCR — no image types, no models, no detection or recognition. It is the inference substrate `gr-ocr-engine` builds on, and it sits behind that crate's `InferenceBackend` trait so another runtime could replace it without touching the pipeline.

## File layout

`src/lib.rs` is the module map only — no code lives there.

- `src/error.rs` — `MnnError` / `MnnResult`. Hand-written `Display`, no `thiserror`, matching `gr_core::SessionError` and `gr_ocr::OcrError`.
- `src/shape.rs` — `Shape`, a `Copy` fixed-capacity extent list (up to `MAX_DIMS = 6`, MNN's own limit). Being `Copy` is what lets a shape be a pool key without allocating.
- `src/config.rs` — `Backend`, `Precision`, `MemoryMode`, `PowerMode`, `RuntimeConfig`. Every enum discriminant is MNN's own value so the FFI layer casts straight across; `config::tests` pins that.
- `src/runtime.rs` — `Runtime`: shared configuration plus the mutex that serializes inference. Cheap to clone.
- `src/model.rs` — `Model`: a loaded `.mnn` graph. `Send` but deliberately `!Sync` (a `PhantomData<Cell<()>>` field), because `session()` takes `&self` and MNN's interpreter is mutated by session creation.
- `src/session.rs` — `Session`: one shape, pinned for life. `input_mut()` → `run()` → `output()`.
- `src/session_pool.rs` — `SessionPool`: the bounded shape→session map. Linear-scanned; bucket tables are a handful of entries. Bounded twice over — sealing closes it to new shapes, and while open it stops adding at its capacity (`MAX_POOLED_SHAPES` = 32 by default) and re-pins its least-recently-used session instead.
- `src/ffi/sys.rs` — raw `extern "C"` declarations for the `gr_mnn_*` shim. Hand-written, not bindgen — the surface is a dozen functions and it keeps `bindgen` out of the build graph.
- `src/ffi/raw.rs` — owning handles (`RuntimeHandle`, `ModelHandle`, `SessionHandle`) that free in `Drop` and expose only sound operations.
- `cpp/gr_mnn.h` / `cpp/gr_mnn.cpp` — the C ABI shim over MNN's C++ API. MNN exposes no stable C API, so this is the only place C++ is spoken.
- `build.rs` — builds MNN via CMake, then the shim via `cc`.
- `tests/mnn_smoke.rs` — the only tests that force the MNN static library to actually link, so they are what catches a broken CMake configuration or a CRT mismatch. They skip (not fail) when no `.mnn` model is present.

## The unsafe rule

**Every `unsafe` block in this crate lives under `src/ffi/`.** `runtime.rs`, `model.rs`, `session.rs`, and `session_pool.rs` are ordinary safe Rust.

`Cargo.toml` does not use `[lints] workspace = true` — it copies the five clippy groups verbatim and sets `unsafe_code = "allow"`, following `gr-hook-abi`. If you add a module that needs `unsafe`, put the unsafe part in `src/ffi/` and call it from your module instead.

## Two MNN behaviours this crate is built around

Both were found the hard way; both have regression tests. Do not "simplify" them back.

### Sessions must not share an MNN runtime

MNN's `Interpreter::createRuntime` + the two-argument `createSession` let sessions share runtime resources, which for CPU means the thread pool **and the memory pool**. The docs frame this as an optimization for "a series of models run serially" — the unstated consequence is that allocating a second session can free the first session's tensor buffers.

A `SessionPool` keeps every bucketed session simultaneously live and writes into their input tensors, so that is fatal: it corrupts memory and faults non-deterministically inside `input_mut`. The shim therefore uses the **one-argument** `createSession(config)`, giving each session its own runtime.

This costs nothing in threads. `ThreadPool::init` keys a process-global `gInstances` map by CPU mask, so every session shares the same OS threads either way. It costs some per-session static memory — the price of correctness, and the RSS win this crate actually delivers comes from pinning shapes, not from pooling arenas.

Guarded by `an_unsealed_pool_runs_several_shapes_off_one_model`.

### `releaseModel()` is not exposed

`Interpreter::releaseModel()` calls `AutoStorage::release()` on the model buffer, but `Content::net` is a FlatBuffers view *into* that buffer and the compiled sessions read their weights through it. Calling it after `createSession` leaves every session pointing at freed memory: the release returns cleanly and the *next* `runSession` faults (STATUS_ACCESS_VIOLATION, reproduced against PP-OCR `det.mnn` on MNN 3.6.1).

It would have saved the on-disk model size — single-digit MB against arenas measured in hundreds. `SessionPool::seal` therefore only drops the `Model`, closing the pool to new shapes without freeing anything.

## Why shape pinning is the whole point

MNN grows a session's scratch arena to the largest input shape it has ever been resized to and never gives it back. Driving one session through a stream of arbitrary shapes ratchets RSS upward for the life of the process — that is exactly what the previous `ocr-rs`-based engine did through `run_dynamic`, and what `gr-ocr`'s `rec_input.rs` width bucketing was written to blunt.

A `SessionPool` inverts it: quantise inputs to a fixed set of shapes and bound how many sessions can be resident, so steady-state memory becomes a property of the pool's capacity and bucket table instead of the input stream. `SessionPool::sealed` is the strictest form — allocate everything at load time, then make a shape outside the set a hard error rather than a silent reshape.

An **open** pool still has a ceiling — its capacity, `MAX_POOLED_SHAPES` (32) unless the caller sets one. Detection geometry follows the ROI, so the detector's pool cannot be pre-declared and has to stay open — but "open" must not mean "unbounded", because every session carries its own arena and nothing ever gives one back. A caller that stops bucketing (a UI sweeping `limit_side_len`, a benchmark cycling geometries) would otherwise ratchet RSS until the process dies.

At capacity an open pool **re-pins its least-recently-used session** to the new shape rather than refusing. That bounds the arena at the largest shape held instead of the sum over all of them — 48.8 MB against 189.9 MB for the six shipped recognition buckets — and the resize is bit-for-bit output-identical to a freshly pinned session, so it costs ~0.4 ms and nothing else. A caller that quantises to a bounded shape set therefore passes a capacity of 1 and pays one resize per shape change; the 32 default is the backstop for callers that do not. Guarded by `an_open_pool_repins_the_lru_session_past_its_capacity` and `a_resized_session_matches_a_freshly_pinned_one_bit_for_bit`.

## Build

`modules/MNN` is a git submodule pinned to tag `3.6.2`; `build.rs` hard-errors with the `git submodule update --init --recursive` instruction when it is empty, the same as `gr-opus`. It tracks the whole upstream tree with `rerun-if-changed`, not just `CMakeLists.txt`, so an edited MNN source reruns CMake even when the bind-mounted `target/` tree holds an older object; the Flatpak manifest deliberately leaves `modules/` mtimes untouched for the same reason.

CMake options that matter (all verified against `modules/MNN/CMakeLists.txt` at the pinned tag):

| Option | Value | Why |
| --- | --- | --- |
| `MNN_WIN_RUNTIME_MT` | ON (MSVC) | the whole MSVC build links the static CRT — see `.cargo/config.toml`. MNN defaults to `/MD`, which collides (LNK2038). |
| `MNN_BUILD_SHARED_LIBS` / `MNN_SEP_BUILD` | OFF | one static archive, no DLL boundary. |
| `MNN_BUILD_TOOLS` | OFF | **defaults to ON upstream** and builds executables we never ship. |
| `MNN_USE_SSE` / `MNN_AVX2` | ON (x86) | runtime-dispatched per CPUID, so this costs build time and binary size but never portability. |
| `MNN_AVX512` | ON on Windows, OFF elsewhere (opt in with `GR_MNN_AVX512=1`) | MNN 3.6.1's AVX512 int8 kernels misdecode Polish diacritics on AMD Zen 4 with GCC 15 (the real GTA3DE frame reads `limuzyne` instead of `limuzynę`); AVX2 is correct. The defect was observed on 3.6.1, so the Linux AVX2 default stays until 3.6.2's int8 path is re-checked. Windows keeps its existing build. |
| `MNN_LOW_MEMORY` | ON | required for weight-quantised (int8) models. |
| `MNN_USE_THREAD_POOL` | ON, `MNN_OPENMP` OFF | no libomp to redistribute, no interaction with rayon elsewhere in the workspace. |
| `CMAKE_CXX_EXTENSIONS` | OFF (Linux) | CMake otherwise appends `-std=gnu++11` after MNN's `-std=c++11` and `-D__STRICT_ANSI__`. GCC 16 (the GNOME 51 Flatpak SDK) predefines `__GLIBCXX_TYPE_INT_N_0=__int128` in GNU mode while libstdc++ 16 enables its strict-mode `std::abs(__int128)` overload, so `<bits/std_abs.h>` sees two identical definitions. Keep the emitted dialect strict, as MNN asks. |
| GPU backends | OFF | the GPU belongs to the game we are reading subtitles out of. |

**3.6.1 → 3.6.2.** The bump was measured over the OCR corpus (five games, four
threads): recognition end to end is speed-neutral (within ±1 ms across two
5-pair controls) and peak RSS is consistently **~8.7 MB lower** on both the full
and the sliced recogniser. Do not claim a latency win for it; the measured gain
is memory. `MNNConvert` is not byte-deterministic (the same input re-converts to
a different hash), so compare behaviour, not file hashes. Also keep conversions
sequential: two `MNNConvert` processes started at the same time in one working
directory produced an all-zero head in this work.

**Prebuilt MNN.** Setting `GR_MNN_PREFIX` to an install prefix (`lib/MNN.lib` + `include/MNN/…`) skips the CMake build entirely; only the shim compiles. This is a local/manual build optimization — no GitHub workflow consumes it; see "Prebuilt native libs" in the root `AGENTS.md`. The prebuilt is produced by running this same `build.rs`, so any CMake option change here automatically yields a new release id; never hand-edit a published asset.

The build is forced to CMake `Release` regardless of Cargo profile, because Rust always links the release MSVC CRT — same reason as `gr-opus/build.rs`. The shim is compiled at `opt_level(3)` because `cc` mirrors Cargo's `OPT_LEVEL` and a `tauri dev` build would otherwise compile it at `/Od`, and both new crates have `[profile.dev.package]` entries in the root `Cargo.toml`.

`cl` rejects `-std:c++11` (its floor is c++14), so the standard flag is only passed on non-MSVC toolchains.

## Zero-copy input

`gr_mnn_session_input` hands back a writable NCHW float buffer. When MNN's own input tensor is already densely packed NCHW on the host (`getDimensionType() == CAFFE` and `elementSize()` matches the logical extent), that *is* the tensor's buffer and writing to it is genuinely zero-copy. Otherwise the shim keeps a staging tensor and commits it inside `gr_mnn_session_run`.

Callers see the same contract either way and nothing allocates per call. `Session::input_is_direct()` reports which path is in use; it is diagnostics only.

## Logging

`tracing::info!` for runtime creation, `debug!` for model load, session creation (with input/output shape, direct-input flag, and MNN's own memory accounting), and pool seal. Nothing logs per inference — that is the hot path. `RUST_LOG=gr_ocr_mnn=debug`.

## Adding a backend option

1. Add the variant to the relevant enum in `src/config.rs` with MNN's own discriminant value, and extend `config::tests::discriminants_match_mnn_enum_values`.
2. Add the field to `RuntimeConfig` and a `with_*` builder if it is a new axis.
3. Thread it through `GrMnnConfig` in `cpp/gr_mnn.h`, `src/ffi/sys.rs`, and `RuntimeHandle::new`.
4. Apply it in `gr_mnn_runtime_create`.
5. If it changes what a session allocates, add a case to `tests/mnn_smoke.rs`.
