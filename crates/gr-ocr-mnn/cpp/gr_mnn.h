/*
 * gr_mnn — a minimal C ABI over the subset of MNN's C++ Interpreter/Session
 * API that `gr-ocr-mnn` uses. MNN exposes no stable C API, so this shim is the
 * only place C++ is spoken; everything above it is Rust.
 *
 * Design notes that the Rust side depends on:
 *
 *  - A session is created at ONE fixed input shape and never resized. Callers
 *    that need several shapes create several sessions (see `session_pool.rs`).
 *    This is deliberate: MNN's `resizeSession` re-plans the graph and grows its
 *    arena monotonically, which is exactly the RSS leak we are replacing.
 *  - `gr_mnn_session_input` hands back a writable float buffer in plain NCHW.
 *    When MNN's own input tensor is already plain NCHW on the host, that IS the
 *    tensor's buffer and writing to it is zero-copy; otherwise the shim keeps a
 *    staging tensor and commits it inside `gr_mnn_session_run`. Either way the
 *    caller sees the same contract and no allocation happens per call.
 *  - Every symbol is prefixed `gr_mnn_` so it can never collide with a real MNN
 *    symbol linked into the same binary.
 *
 * All functions are exception-free; failures come back as a negative
 * `GrMnnStatus` or a NULL handle.
 */

#ifndef GR_MNN_H
#define GR_MNN_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes. 0 is success; everything else is a failure. Kept in sync with
 * `MnnError` in src/error.rs. */
typedef enum {
    GR_MNN_OK = 0,
    GR_MNN_ERR_NULL_ARG = -1,
    GR_MNN_ERR_LOAD = -2,
    GR_MNN_ERR_CREATE_SESSION = -3,
    GR_MNN_ERR_NO_INPUT = -4,
    GR_MNN_ERR_NO_OUTPUT = -5,
    GR_MNN_ERR_RUN = -6,
    GR_MNN_ERR_SHAPE = -7
} GrMnnStatus;

/* Mirrors MNN::BackendConfig's enums plus the forward type. Values are the raw
 * MNN enum values so the shim can cast straight across. */
typedef struct {
    int forward_type; /* MNNForwardType; 0 = MNN_FORWARD_CPU */
    int num_thread;
    int precision; /* 0 Normal, 1 High, 2 Low (fp16), 3 Low_BF16 */
    int memory;    /* 0 Normal, 1 High, 2 Low */
    int power;     /* 0 Normal, 1 High, 2 Low */
} GrMnnConfig;

typedef struct GrMnnRuntime GrMnnRuntime;
typedef struct GrMnnModel GrMnnModel;
typedef struct GrMnnSession GrMnnSession;

/* Holds the schedule/backend configuration every session is created with.
 *
 * It deliberately does NOT hold a shared `MNN::RuntimeInfo`: sharing one across
 * simultaneously-live sessions also shares MNN's memory pool, which lets a new
 * session free an older one's tensor buffers. MNN's thread pool is a separate,
 * process-global singleton, so sessions share threads either way. */
GrMnnRuntime* gr_mnn_runtime_create(const GrMnnConfig* cfg);
void gr_mnn_runtime_destroy(GrMnnRuntime* rt);

GrMnnModel* gr_mnn_model_create_from_file(const char* path);
GrMnnModel* gr_mnn_model_create_from_buffer(const void* buffer, size_t len);
void gr_mnn_model_destroy(GrMnnModel* model);

/* NOTE: MNN's `Interpreter::releaseModel()` is deliberately NOT exposed.
 * It calls `AutoStorage::release()` on the model buffer, but `Content::net` is
 * a FlatBuffers view *into* that buffer and the compiled sessions read their
 * weights through it. Calling it after `createSession` therefore leaves every
 * session pointing at freed memory: the release itself returns cleanly and the
 * next `runSession` faults (STATUS_ACCESS_VIOLATION, reproduced against
 * PP-OCR det.mnn on MNN 3.6.1). It would have saved the on-disk model size —
 * single-digit MB against arenas measured in hundreds — which is not worth a
 * use-after-free on the inference path. */

/* Creates a session pinned to `dims` (NCHW, `ndims` entries) and allocates it.
 * Returns NULL on failure. The session borrows `model` and `rt`; both must
 * outlive it. */
GrMnnSession* gr_mnn_session_create(GrMnnModel* model,
                                    GrMnnRuntime* rt,
                                    const int* dims,
                                    int ndims);
void gr_mnn_session_destroy(GrMnnSession* session);

/* Re-pins an existing session to a new input shape, in place.
 *
 * Invalidates every pointer previously returned by `gr_mnn_session_input` /
 * `gr_mnn_session_output`; the caller must re-fetch both after this returns.
 * MNN grows a session's arena to the largest shape it has ever been resized
 * to and never shrinks it, so the steady-state cost is the largest shape used,
 * not the sum over shapes. */
GrMnnStatus gr_mnn_session_resize(GrMnnSession* session, const int* dims, int ndims);

/* Writable NCHW float input buffer, `gr_mnn_session_input_len` elements long.
 * Valid until the session is destroyed. */
float* gr_mnn_session_input(GrMnnSession* session);
size_t gr_mnn_session_input_len(const GrMnnSession* session);

/* True when writes to the input buffer land directly in MNN's tensor (no
 * commit memcpy on run). Diagnostics only — the contract is the same either
 * way. */
int gr_mnn_session_input_is_direct(const GrMnnSession* session);

GrMnnStatus gr_mnn_session_run(GrMnnSession* session);

/* Readable NCHW float output buffer, valid until the next `run`. */
const float* gr_mnn_session_output(const GrMnnSession* session);
size_t gr_mnn_session_output_len(const GrMnnSession* session);
int gr_mnn_session_output_ndims(const GrMnnSession* session);
int gr_mnn_session_output_dim(const GrMnnSession* session, int index);

/* Session memory in MB as reported by MNN, or -1 when unavailable. */
float gr_mnn_session_memory_mb(const GrMnnSession* session);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* GR_MNN_H */
