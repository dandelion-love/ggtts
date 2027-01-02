#include "decision.h"
#include "llama.h"
#include <memory>
#include <mutex>
#include <string>

namespace fold8 {
std::string eval_choice(DecisionModel *, const std::string &);
}

// A worker owns its handle for one sequential review. Never share a result
// buffer between isolates. Dart copies each reply before the next call.
struct Session {
    std::atomic_bool stop{false};
    fold8::DecisionModel *model = nullptr;
    std::string reply;
    ~Session() { if (model) fold8::close_decision(model); }
};

#define API extern "C" __attribute__((visibility("default")))
API Session *director_open(const char *path) {
    static std::once_flag init;
    try {
        std::call_once(init, [] { llama_backend_init(); });
        auto session = std::make_unique<Session>();
        session->model = fold8::open_decision(path, 3, &session->stop);
        return session->model ? session.release() : nullptr;
    } catch (...) { return nullptr; }
}
API const char *director_choice(Session *session, const char *prompt) {
    try {
        session->reply = fold8::eval_choice(session->model, prompt);
        return session->reply.c_str();
    } catch (...) { return nullptr; }
}
API void director_close(Session *session) { delete session; }
