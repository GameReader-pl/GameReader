#include "gr_mnn.h"

#include <MNN/Interpreter.hpp>
#include <MNN/MNNForwardType.h>
#include <MNN/Tensor.hpp>

#include <string>
#include <vector>

namespace {

// Keeps the ScheduleConfig and its BackendConfig alive together: MNN's
// ScheduleConfig holds a *borrowed* BackendConfig pointer and createSession
// reads it again, so neither may be a temporary.
//
// Note what is NOT here: a shared `MNN::RuntimeInfo`. MNN's docs describe
// `createRuntime` + the two-argument `createSession` as a way for "a series of
// models run serially" to share runtime resources — for CPU that means the
// thread pool *and the memory pool*. Sharing the memory pool means allocating a
// second session can free the first session's tensor buffers, which is fatal
// here: a SessionPool keeps every bucketed session simultaneously live and
// writes into their input tensors. Doing that corrupted memory and faulted
// non-deterministically inside `input_mut`.
//
// Letting each session build its own runtime costs nothing in threads —
// `ThreadPool::init` keys a process-global `gInstances` map by CPU mask, so all
// sessions still share the same OS threads regardless. It costs some per-session
// static memory, which is the price of correctness, and the RSS win this crate
// is actually built on comes from pinning shapes, not from pooling arenas.
struct Runtime {
    MNN::BackendConfig backend;
    MNN::ScheduleConfig schedule;
};

// Per-session state. `stage` is only allocated when MNN's own tensor is not a
// plain host-side NCHW buffer we can read or write in place.
struct Port {
    MNN::Tensor* tensor = nullptr; // borrowed from the session
    MNN::Tensor* stage = nullptr;  // owned; null when direct access works
    size_t len = 0;

    bool direct() const {
        return stage == nullptr;
    }

    float* data() const {
        return stage != nullptr ? stage->host<float>() : tensor->host<float>();
    }
};

struct Session {
    MNN::Interpreter* net = nullptr; // borrowed from the model
    MNN::Session* session = nullptr;
    Port in;
    Port out;
    std::vector<int> out_dims;
};

// MNN can hand back a tensor that is either a plain NCHW host buffer (which we
// can touch directly) or a reordered/device one (NC4HW4, or a non-CPU backend).
// Only the former is safe to alias.
bool is_plain_host_nchw(const MNN::Tensor* t) {
    if (t == nullptr || t->host<float>() == nullptr) {
        return false;
    }
    if (t->getDimensionType() != MNN::Tensor::CAFFE) {
        return false;
    }
    // `size()`/`elementSize()` account for reordering padding; if they disagree
    // with the logical extent the buffer is not densely packed NCHW.
    long long logical = 1;
    for (int i = 0; i < t->dimensions(); ++i) {
        logical *= t->length(i);
    }
    return static_cast<long long>(t->elementSize()) == logical;
}

// Binds a port to a session tensor, allocating a staging tensor only if the
// tensor cannot be aliased directly.
void bind_port(Port* port, MNN::Tensor* tensor) {
    port->tensor = tensor;
    if (is_plain_host_nchw(tensor)) {
        port->stage = nullptr;
    } else {
        port->stage = new MNN::Tensor(tensor, MNN::Tensor::CAFFE, true);
    }
    const MNN::Tensor* measured = port->stage != nullptr ? port->stage : tensor;
    port->len = static_cast<size_t>(measured->elementSize());
}

void free_port(Port* port) {
    if (port->stage != nullptr) {
        MNN::Tensor::destroy(port->stage);
        port->stage = nullptr;
    }
    port->tensor = nullptr;
    port->len = 0;
}

} // namespace

extern "C" {

GrMnnRuntime* gr_mnn_runtime_create(const GrMnnConfig* cfg) {
    if (cfg == nullptr) {
        return nullptr;
    }
    Runtime* rt = new Runtime();
    rt->backend.precision = static_cast<MNN::BackendConfig::PrecisionMode>(cfg->precision);
    rt->backend.memory = static_cast<MNN::BackendConfig::MemoryMode>(cfg->memory);
    rt->backend.power = static_cast<MNN::BackendConfig::PowerMode>(cfg->power);

    rt->schedule.type = static_cast<MNNForwardType>(cfg->forward_type);
    rt->schedule.numThread = cfg->num_thread;
    rt->schedule.backupType = MNN_FORWARD_CPU;
    rt->schedule.backendConfig = &rt->backend;
    return reinterpret_cast<GrMnnRuntime*>(rt);
}

void gr_mnn_runtime_destroy(GrMnnRuntime* handle) {
    delete reinterpret_cast<Runtime*>(handle);
}

GrMnnModel* gr_mnn_model_create_from_file(const char* path) {
    if (path == nullptr) {
        return nullptr;
    }
    MNN::Interpreter* net = MNN::Interpreter::createFromFile(path);
    if (net == nullptr) {
        return nullptr;
    }
    // Session_Release drops the per-op debug bookkeeping that
    // runSessionWithCallBack would need; we never call it.
    net->setSessionMode(MNN::Interpreter::Session_Release);
    return reinterpret_cast<GrMnnModel*>(net);
}

GrMnnModel* gr_mnn_model_create_from_buffer(const void* buffer, size_t len) {
    if (buffer == nullptr || len == 0) {
        return nullptr;
    }
    MNN::Interpreter* net = MNN::Interpreter::createFromBuffer(buffer, len);
    if (net == nullptr) {
        return nullptr;
    }
    net->setSessionMode(MNN::Interpreter::Session_Release);
    return reinterpret_cast<GrMnnModel*>(net);
}

void gr_mnn_model_destroy(GrMnnModel* handle) {
    if (handle != nullptr) {
        MNN::Interpreter::destroy(reinterpret_cast<MNN::Interpreter*>(handle));
    }
}

GrMnnSession* gr_mnn_session_create(GrMnnModel* model_handle,
                                    GrMnnRuntime* rt_handle,
                                    const int* dims,
                                    int ndims) {
    if (model_handle == nullptr || rt_handle == nullptr || dims == nullptr || ndims <= 0) {
        return nullptr;
    }
    MNN::Interpreter* net = reinterpret_cast<MNN::Interpreter*>(model_handle);
    Runtime* rt = reinterpret_cast<Runtime*>(rt_handle);

    // One-argument overload on purpose: MNN then builds this session its own
    // Runtime, so its tensor buffers are not shared with — and cannot be freed
    // by — any other pooled session. See the comment on `struct Runtime`.
    MNN::Session* raw = net->createSession(rt->schedule);
    if (raw == nullptr) {
        return nullptr;
    }

    MNN::Tensor* input = net->getSessionInput(raw, nullptr);
    if (input == nullptr) {
        net->releaseSession(raw);
        return nullptr;
    }

    // Pin the shape once, here, and never again for the life of the session.
    std::vector<int> shape(dims, dims + ndims);
    net->resizeTensor(input, shape);
    net->resizeSession(raw);

    MNN::Tensor* output = net->getSessionOutput(raw, nullptr);
    if (output == nullptr) {
        net->releaseSession(raw);
        return nullptr;
    }

    Session* s = new Session();
    s->net = net;
    s->session = raw;
    // Re-fetch after resize: resizeSession can reallocate tensor buffers.
    bind_port(&s->in, net->getSessionInput(raw, nullptr));
    bind_port(&s->out, net->getSessionOutput(raw, nullptr));
    s->out_dims = s->out.tensor->shape();
    return reinterpret_cast<GrMnnSession*>(s);
}

GrMnnStatus gr_mnn_session_resize(GrMnnSession* handle, const int* dims, int ndims) {
    Session* s = reinterpret_cast<Session*>(handle);
    if (s == nullptr || dims == nullptr || ndims <= 0) {
        return GR_MNN_ERR_NULL_ARG;
    }
    // The staging tensors describe the *old* extents, and `resizeSession` may
    // reallocate the session's own buffers, so both ports are torn down first
    // and rebound afterwards — same order `gr_mnn_session_create` uses.
    free_port(&s->in);
    free_port(&s->out);

    MNN::Tensor* input = s->net->getSessionInput(s->session, nullptr);
    if (input == nullptr) {
        return GR_MNN_ERR_NO_INPUT;
    }
    std::vector<int> shape(dims, dims + ndims);
    s->net->resizeTensor(input, shape);
    s->net->resizeSession(s->session);

    MNN::Tensor* output = s->net->getSessionOutput(s->session, nullptr);
    if (output == nullptr) {
        return GR_MNN_ERR_NO_OUTPUT;
    }
    bind_port(&s->in, s->net->getSessionInput(s->session, nullptr));
    bind_port(&s->out, output);
    s->out_dims = s->out.tensor->shape();
    return GR_MNN_OK;
}

void gr_mnn_session_destroy(GrMnnSession* handle) {
    Session* s = reinterpret_cast<Session*>(handle);
    if (s == nullptr) {
        return;
    }
    free_port(&s->in);
    free_port(&s->out);
    if (s->net != nullptr && s->session != nullptr) {
        s->net->releaseSession(s->session);
    }
    delete s;
}

float* gr_mnn_session_input(GrMnnSession* handle) {
    Session* s = reinterpret_cast<Session*>(handle);
    return s == nullptr ? nullptr : s->in.data();
}

size_t gr_mnn_session_input_len(const GrMnnSession* handle) {
    const Session* s = reinterpret_cast<const Session*>(handle);
    return s == nullptr ? 0 : s->in.len;
}

int gr_mnn_session_input_is_direct(const GrMnnSession* handle) {
    const Session* s = reinterpret_cast<const Session*>(handle);
    return (s != nullptr && s->in.direct()) ? 1 : 0;
}

GrMnnStatus gr_mnn_session_run(GrMnnSession* handle) {
    Session* s = reinterpret_cast<Session*>(handle);
    if (s == nullptr) {
        return GR_MNN_ERR_NULL_ARG;
    }
    if (!s->in.direct()) {
        s->in.tensor->copyFromHostTensor(s->in.stage);
    }
    if (s->net->runSession(s->session) != MNN::NO_ERROR) {
        return GR_MNN_ERR_RUN;
    }
    if (!s->out.direct()) {
        s->out.tensor->copyToHostTensor(s->out.stage);
    }
    return GR_MNN_OK;
}

const float* gr_mnn_session_output(const GrMnnSession* handle) {
    const Session* s = reinterpret_cast<const Session*>(handle);
    return s == nullptr ? nullptr : s->out.data();
}

size_t gr_mnn_session_output_len(const GrMnnSession* handle) {
    const Session* s = reinterpret_cast<const Session*>(handle);
    return s == nullptr ? 0 : s->out.len;
}

int gr_mnn_session_output_ndims(const GrMnnSession* handle) {
    const Session* s = reinterpret_cast<const Session*>(handle);
    return s == nullptr ? 0 : static_cast<int>(s->out_dims.size());
}

int gr_mnn_session_output_dim(const GrMnnSession* handle, int index) {
    const Session* s = reinterpret_cast<const Session*>(handle);
    if (s == nullptr || index < 0 || index >= static_cast<int>(s->out_dims.size())) {
        return 0;
    }
    return s->out_dims[static_cast<size_t>(index)];
}

float gr_mnn_session_memory_mb(const GrMnnSession* handle) {
    const Session* s = reinterpret_cast<const Session*>(handle);
    if (s == nullptr) {
        return -1.0f;
    }
    float mb = -1.0f;
    if (!s->net->getSessionInfo(s->session, MNN::Interpreter::MEMORY, &mb)) {
        return -1.0f;
    }
    return mb;
}

} // extern "C"
