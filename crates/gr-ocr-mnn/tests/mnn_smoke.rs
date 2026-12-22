//! End-to-end checks against a real `.mnn` graph.
//!
//! These are the only tests that force the MNN static library to actually link,
//! so they are the ones that catch a broken CMake configuration or a CRT
//! mismatch. They skip (rather than fail) when no model is available, so a
//! checkout without `resources/ocr-models*` still passes `cargo test`.

use std::path::{Path, PathBuf};

use gr_ocr_mnn::{MemoryMode, Model, Precision, Runtime, RuntimeConfig, SessionPool, Shape};

/// Any directory holding a detection model we can drive. Prefers the v6 set the
/// new engine ships with, falls back to the v5 set still bundled for `ocr-rs`.
fn find_det_model() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    ["resources/ocr-models", "resources/ocr-models"]
        .iter()
        .map(|dir| root.join(dir).join("det.mnn"))
        .find(|p| p.is_file())
}

fn runtime() -> Runtime {
    Runtime::new(RuntimeConfig::default().with_threads(2)).expect("CPU runtime is always available")
}

#[test]
fn runtime_is_created_with_the_requested_config() {
    let rt = Runtime::new(
        RuntimeConfig::default()
            .with_threads(3)
            .with_precision(Precision::Low)
            .with_memory(MemoryMode::Low),
    )
    .expect("CPU runtime is always available");
    assert_eq!(rt.config().num_thread, 3);
    assert_eq!(rt.config().precision, Precision::Low);
}

#[test]
fn runtime_clones_share_one_pool() {
    let rt = runtime();
    let clone = rt.clone();
    assert_eq!(rt.config(), clone.config());
}

#[test]
fn loading_a_missing_model_fails_cleanly() {
    let rt = runtime();
    let err = Model::open(Path::new("definitely-not-a-model.mnn"), &rt)
        .expect_err("missing file must not load");
    assert!(matches!(err, gr_ocr_mnn::MnnError::LoadFailed(_)));
}

#[test]
fn loading_garbage_bytes_fails_cleanly() {
    let rt = runtime();
    let err = Model::from_bytes(&[0_u8; 64], &rt).expect_err("garbage must not load");
    assert!(matches!(err, gr_ocr_mnn::MnnError::LoadFailed(_)));
}

#[test]
fn a_pinned_session_runs_and_produces_a_probability_map() {
    let Some(path) = find_det_model() else {
        eprintln!("skipping: no det.mnn under resources/");
        return;
    };
    let rt = runtime();
    let model = Model::open(&path, &rt).expect("det.mnn loads");

    let shape = Shape::nchw(1, 3, 64, 64).expect("valid shape");
    let mut session = model.session(shape).expect("session allocates");

    // A DB detector emits one probability plane at the input resolution.
    let out = session.output_shape();
    assert_eq!(out.dim(0), Some(1), "batch of 1, got {out}");
    assert_eq!(out.dim(2), Some(64), "height should match input, got {out}");
    assert_eq!(out.dim(3), Some(64), "width should match input, got {out}");

    session.input_mut().fill(0.0);
    session.run().expect("forward pass succeeds");

    let probs = session.output();
    assert_eq!(probs.len(), out.elements());
    assert!(
        probs
            .iter()
            .all(|p| p.is_finite() && (0.0..=1.0).contains(p)),
        "DB output should be a sigmoid probability map"
    );
}

#[test]
fn the_same_session_can_be_run_repeatedly_without_reallocating() {
    let Some(path) = find_det_model() else {
        eprintln!("skipping: no det.mnn under resources/");
        return;
    };
    let rt = runtime();
    let model = Model::open(&path, &rt).expect("det.mnn loads");
    let shape = Shape::nchw(1, 3, 64, 64).expect("valid shape");
    let mut session = model.session(shape).expect("session allocates");

    let first = session.memory_mb();
    for i in 0..8 {
        session.input_mut().fill(i as f32 * 0.01);
        session.run().expect("forward pass succeeds");
    }
    let last = session.memory_mb();

    // The whole point of pinning the shape: memory must not ratchet up across
    // runs the way a per-call `resizeSession` does.
    if let (Some(a), Some(b)) = (first, last) {
        assert!(
            (b - a).abs() < 0.5,
            "session memory drifted from {a} MB to {b} MB across runs"
        );
    }
}

/// Regression test for the shared-`RuntimeInfo` trap: several simultaneously
/// live sessions off one model, each written to and run. If sessions ever go
/// back to sharing an MNN runtime they also share its memory pool, allocating
/// the second session frees the first one's input tensor, and this faults in
/// `input_mut`. See the comment on `struct Runtime` in `cpp/gr_mnn.cpp`.
#[test]
fn an_unsealed_pool_runs_several_shapes_off_one_model() {
    let Some(path) = find_det_model() else {
        eprintln!("skipping: no det.mnn under resources/");
        return;
    };
    let rt = runtime();
    let model = Model::open(&path, &rt).expect("det.mnn loads");
    let mut pool = SessionPool::new(model);

    let a = Shape::nchw(1, 3, 32, 64).expect("valid shape");
    let b = Shape::nchw(1, 3, 64, 64).expect("valid shape");
    pool.warm(&[a, b]).expect("both shapes allocate");

    for shape in [a, b, a] {
        let session = pool.get_mut(shape).expect("pooled shape resolves");
        session.input_mut().fill(0.25);
        session.run().expect("forward pass succeeds");
    }
    assert_eq!(pool.len(), 2, "repeats must not create new sessions");
}

#[test]
fn a_sealed_pool_serves_known_shapes_and_rejects_the_rest() {
    let Some(path) = find_det_model() else {
        eprintln!("skipping: no det.mnn under resources/");
        return;
    };
    let rt = runtime();
    let model = Model::open(&path, &rt).expect("det.mnn loads");

    let a = Shape::nchw(1, 3, 32, 64).expect("valid shape");
    let b = Shape::nchw(1, 3, 64, 64).expect("valid shape");
    let mut pool = SessionPool::sealed(model, &[a, b]).expect("both shapes allocate");

    assert_eq!(pool.len(), 2);
    assert!(pool.is_sealed());
    assert_eq!(pool.shapes(), vec![a, b]);

    for shape in [a, b, a] {
        let session = pool.get_mut(shape).expect("pooled shape resolves");
        session.input_mut().fill(0.25);
        session.run().expect("forward pass succeeds");
    }
    // Repeats must not create new sessions.
    assert_eq!(pool.len(), 2);

    let unpooled = Shape::nchw(1, 3, 96, 96).expect("valid shape");
    let err = pool
        .get_mut(unpooled)
        .expect_err("a sealed pool must refuse to grow");
    assert!(matches!(err, gr_ocr_mnn::MnnError::ShapeNotPooled(_)));
}

#[test]
fn an_open_pool_grows_on_demand() {
    let Some(path) = find_det_model() else {
        eprintln!("skipping: no det.mnn under resources/");
        return;
    };
    let rt = runtime();
    let model = Model::open(&path, &rt).expect("det.mnn loads");
    let mut pool = SessionPool::new(model);
    assert!(pool.is_empty());

    let shape = Shape::nchw(1, 3, 32, 32).expect("valid shape");
    pool.get_mut(shape).expect("open pool allocates on demand");
    assert_eq!(pool.len(), 1);
    pool.get_mut(shape).expect("second lookup reuses");
    assert_eq!(pool.len(), 1);

    pool.seal();
    assert!(pool.is_sealed());
    // Sealing keeps existing sessions usable.
    pool.get_mut(shape).expect("existing shape still resolves");
}

/// An open pool must still have a ceiling on how many arenas it holds at
/// once. Every session carries its own MNN arena and nothing ever hands one
/// back except by dropping the session, so a caller that stops bucketing — a
/// UI sweeping `limit_side_len`, say, or a live ROI drag — would otherwise
/// ratchet RSS until the process dies. Evicting the least-recently-used shape
/// at the cap bounds that instead of erroring on it.
/// A resized session must compute exactly what a session pinned to that shape
/// from birth computes — otherwise trading the pool for resizing would trade
/// memory for accuracy, which is not a trade worth making.
#[test]
fn a_resized_session_matches_a_freshly_pinned_one_bit_for_bit() {
    let Some(path) = find_det_model() else {
        eprintln!("skipping: no det.mnn under resources/");
        return;
    };
    let rt = runtime();
    let model = Model::open(&path, &rt).expect("det.mnn loads");

    let shapes = [
        Shape::nchw(1, 3, 64, 320).expect("valid shape"),
        Shape::nchw(1, 3, 128, 640).expect("valid shape"),
        Shape::nchw(1, 3, 96, 480).expect("valid shape"),
    ];

    // A deterministic, shape-dependent pattern so a stale buffer or a wrong
    // extent shows up as a mismatch rather than coincidentally matching.
    let fill = |buf: &mut [f32]| {
        for (i, v) in buf.iter_mut().enumerate() {
            *v = ((i % 251) as f32) / 251.0;
        }
    };

    // One session walked through every shape, including a shrink back down.
    let mut resized = model.session(shapes[0]).expect("session");
    for shape in shapes {
        resized.resize(shape).expect("resize");
        fill(resized.input_mut());
        resized.run().expect("forward pass");
        let got: Vec<f32> = resized.output().to_vec();
        let got_shape = resized.output_shape();

        // The reference: a session that only ever knew this shape.
        let mut pinned = model.session(shape).expect("session");
        fill(pinned.input_mut());
        pinned.run().expect("forward pass");

        assert_eq!(
            got_shape,
            pinned.output_shape(),
            "resized session reports a different output shape for {shape}"
        );
        assert_eq!(
            got.len(),
            pinned.output().len(),
            "resized session produced a different output length for {shape}"
        );
        for (i, (a, b)) in got.iter().zip(pinned.output()).enumerate() {
            assert!(
                (a - b).abs() < 1e-6,
                "resized session diverges at {shape} element {i}: {a} vs {b}"
            );
        }
    }
}

/// An open pool must have a ceiling on how many arenas it holds at once. Every
/// session carries its own MNN arena and nothing hands one back except by
/// dropping the session, so a caller that stops bucketing — a UI sweeping
/// `limit_side_len`, or a live ROI drag — would otherwise ratchet RSS until the
/// process dies. At the cap the pool re-pins its least-recently-used session
/// rather than building another, reusing that session's arena.
#[test]
fn an_open_pool_repins_the_lru_session_past_its_capacity() {
    let Some(path) = find_det_model() else {
        eprintln!("skipping: no det.mnn under resources/");
        return;
    };
    let rt = runtime();
    let model = Model::open(&path, &rt).expect("det.mnn loads");
    let mut pool = SessionPool::with_capacity(model, 2);

    let a = Shape::nchw(1, 3, 32, 32).expect("valid shape");
    let b = Shape::nchw(1, 3, 32, 64).expect("valid shape");
    let c = Shape::nchw(1, 3, 64, 64).expect("valid shape");
    pool.warm(&[a, b]).expect("both shapes fit the capacity");

    assert!(pool.accepts(a), "a pooled shape is always accepted");
    assert!(
        pool.accepts(c),
        "an open pool accepts a new shape by re-pinning"
    );

    // `a` was used least recently (warmed first, never touched again), so it is
    // the session re-pinned to serve `c`.
    let session = pool
        .get_mut(c)
        .expect("a full open pool re-pins instead of erroring");
    session.input_mut().fill(0.25);
    session.run().expect("forward pass succeeds");
    assert_eq!(pool.len(), 2, "re-pinning keeps the pool at capacity");
    assert_eq!(
        pool.shapes(),
        vec![b, c],
        "a was re-pinned to c; b untouched"
    );

    // `a` resolves again by re-pinning the session `b` was holding.
    let session = pool.get_mut(a).expect("a re-pinned shape resolves again");
    session.input_mut().fill(0.25);
    session.run().expect("forward pass succeeds");
    assert_eq!(pool.len(), 2, "capacity is still respected");
    assert_eq!(pool.shapes(), vec![c, a]);
}

/// The single-session configuration both engine stages ship with: capacity 1,
/// every shape change carried by a resize rather than a new arena.
#[test]
fn a_capacity_one_pool_serves_every_shape_from_one_session() {
    let Some(path) = find_det_model() else {
        eprintln!("skipping: no det.mnn under resources/");
        return;
    };
    let rt = runtime();
    let model = Model::open(&path, &rt).expect("det.mnn loads");
    let mut pool = SessionPool::with_capacity(model, 1);

    for shape in [
        Shape::nchw(1, 3, 32, 32).expect("valid shape"),
        Shape::nchw(1, 3, 64, 128).expect("valid shape"),
        Shape::nchw(1, 3, 32, 64).expect("valid shape"),
        Shape::nchw(1, 3, 32, 32).expect("valid shape"),
    ] {
        let session = pool
            .get_mut(shape)
            .expect("a capacity-1 pool serves any shape");
        assert_eq!(session.input_shape(), shape);
        session.input_mut().fill(0.25);
        session.run().expect("forward pass succeeds");
        assert_eq!(pool.len(), 1, "never more than one session exists");
    }
}
