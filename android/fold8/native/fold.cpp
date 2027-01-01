#include "decision.h"
#include "llama.h"
#include <chrono>
#include <jni.h>
#include <memory>
#include <mutex>
#include <nlohmann/json.hpp>
#include <stdexcept>
#include <vector>

namespace {
using namespace fold8;
using Clock = std::chrono::steady_clock;
using json = nlohmann::json;
double ms(Clock::time_point start) {
    return std::chrono::duration<double, std::milli>(Clock::now() - start).count();
}

// The single Java worker owns the entire lifetime. Cancellation never dereferences a handle.
std::atomic_bool cancelled{false};
std::once_flag backend;
struct Session {
    std::unique_ptr<DecisionModel, decltype(&close_decision)> decision{nullptr, close_decision};
    std::unique_ptr<llama_model, decltype(&llama_model_free)> model{nullptr, llama_model_free};
    std::unique_ptr<llama_context, decltype(&llama_free)> ctx{nullptr, llama_free};
    bool mini = false;
    Clock::time_point deadline;
    static bool interrupt(void *data) {
        return cancelled.load() || Clock::now() > static_cast<Session *>(data)->deadline;
    }

    void open(const std::string &path, int kind, int threads) {
        std::call_once(backend, [] { llama_backend_init(); });
        if (kind == 0) {
            decision.reset(open_decision(path, threads, &cancelled));
            if (!decision)
                throw std::runtime_error("decision load");
            return;
        }
        mini = kind == 2;
        auto mp = llama_model_default_params();
        mp.n_gpu_layers = 0;
        mp.progress_callback = [](float, void *) { return !cancelled.load(); };
        model.reset(llama_model_load_from_file(path.c_str(), mp));
        if (!model)
            throw std::runtime_error("model load");
        auto p = llama_context_default_params();
        p.n_ctx = 1024;
        p.n_batch = 1024;
        p.n_ubatch = 256;
        p.n_threads = p.n_threads_batch = threads;
        deadline = Clock::now() + std::chrono::seconds(120);
        p.abort_callback = interrupt;
        p.abort_callback_data = this;
        ctx.reset(llama_init_from_model(model.get(), p));
        if (!ctx)
            throw std::runtime_error("context load");
    }

    std::string generate(const std::string &user, const std::string &grammar, int limit) {
        auto start = Clock::now();
        deadline = start + std::chrono::seconds(120);
        auto *vocab = llama_model_get_vocab(model.get());
        // The pinned single-user templates with enable_thinking=false and no tools.
        std::string chat = "<|im_start|>user\n" + user + "<|im_end|>\n<|im_start|>assistant\n";
        chat += mini ? "<think>\n\n</think>\n\n" : "<think></think>";
        std::vector<llama_token> ids(1024);
        ids[0] = llama_vocab_bos(vocab);
        int offset = ids[0] == LLAMA_TOKEN_NULL ? 0 : 1;
        int n = llama_tokenize(vocab, chat.data(), chat.size(), ids.data() + offset, ids.size() - offset,
                               false, true);
        if (n <= 0 || n + offset + limit > 1024)
            throw std::runtime_error("input cap");
        n += offset;
        llama_memory_clear(llama_get_memory(ctx.get()), true);
        auto *grammarSampler = llama_sampler_init_grammar(vocab, grammar.c_str(), "root");
        if (!grammarSampler)
            throw std::runtime_error("invalid grammar");
        std::unique_ptr<llama_sampler, decltype(&llama_sampler_free)> chain(
            llama_sampler_chain_init(llama_sampler_chain_default_params()), llama_sampler_free);
        llama_sampler_chain_add(chain.get(), grammarSampler);
        llama_sampler_chain_add(chain.get(), llama_sampler_init_greedy());
        std::unique_ptr<llama_batch_ext, decltype(&llama_batch_ext_free)> batch(
            llama_batch_ext_init(ctx.get()), llama_batch_ext_free);
        if (!batch)
            throw std::runtime_error("batch allocation");
        llama_pos pos = 0;
        auto decode = [&](llama_token *data, int count) {
            llama_batch_ext_clear(batch.get());
            for (int i = 0; i < count; i++, pos++) {
                if (llama_batch_ext_add_token(batch.get(), 0, data[i]) != i ||
                    !llama_batch_ext_set_pos(batch.get(), i, &pos))
                    throw std::runtime_error("bad input token");
            }
            if (!llama_batch_ext_set_output_logits(batch.get(), count - 1, true) || interrupt(this) ||
                llama_process(ctx.get(), LLAMA_PROCESS_TYPE_DECODE, batch.get()) != 0)
                throw std::runtime_error("generation interrupted");
            llama_synchronize(ctx.get());
        };
        auto pre = Clock::now();
        decode(ids.data(), n);
        double prefill = ms(pre), first = 0;
        std::string out;
        bool complete = false;
        int count = 0;
        while (count < limit) {
            auto token = llama_sampler_sample(chain.get(), ctx.get(), -1);
            if (count == 0)
                first = ms(start);
            if (llama_vocab_is_eog(vocab, token)) {
                complete = true;
                break;
            }
            char piece[1024];
            auto len = llama_token_to_piece(vocab, token, piece, sizeof piece, 0, false);
            if (len < 0)
                throw std::runtime_error("piece overflow");
            out.append(piece, len);
            count++;
            decode(&token, 1);
        }
        return json{{"text", complete ? out : ""},   {"truncated", !complete},  {"input_tokens", n},
                    {"output_tokens", count},        {"first_token_ms", first}, {"prefill_ms", prefill},
                    {"decode_ms", ms(start) - first}}
            .dump();
    }
};

std::string bytes(JNIEnv *env, jbyteArray input) {
    std::string data(env->GetArrayLength(input), '\0');
    env->GetByteArrayRegion(input, 0, data.size(), reinterpret_cast<jbyte *>(data.data()));
    return data;
}
void fail(JNIEnv *env, const char *reason) {
    env->ThrowNew(env->FindClass("java/lang/IllegalStateException"), reason);
}
} // namespace
extern "C" JNIEXPORT void JNICALL Java_dev_ggtts_fold8_Engine_signal(JNIEnv *, jclass, jboolean stop) {
    cancelled.store(stop);
}
extern "C" JNIEXPORT jlong JNICALL Java_dev_ggtts_fold8_Engine_open(JNIEnv *env, jclass, jbyteArray file,
                                                                    jint kind, jint threads) {
    try {
        auto session = std::make_unique<Session>();
        session->open(bytes(env, file), kind, threads);
        return reinterpret_cast<jlong>(session.release());
    } catch (const std::exception &e) {
        fail(env, e.what());
        return 0;
    }
}
extern "C" JNIEXPORT jbyteArray JNICALL Java_dev_ggtts_fold8_Engine_predict(JNIEnv *env, jclass,
                                                                            jlong handle, jbyteArray a,
                                                                            jbyteArray b, jint cap,
                                                                            jint prompt) {
    try {
        auto *s = reinterpret_cast<Session *>(handle);
        std::string result = s->decision
                                 ? infer_decision(s->decision.get(), bytes(env, a), bytes(env, b),
                                                  prompt == -8 ? 8 : (prompt < 0 ? 0 : prompt), prompt >= 0)
                                 : s->generate(bytes(env, a), bytes(env, b), cap);
        auto out = env->NewByteArray(result.size());
        if (out)
            env->SetByteArrayRegion(out, 0, result.size(),
                                    reinterpret_cast<const jbyte *>(result.data()));
        return out;
    } catch (const std::exception &e) {
        fail(env, e.what());
        return nullptr;
    }
}
extern "C" JNIEXPORT void JNICALL Java_dev_ggtts_fold8_Engine_close(JNIEnv *, jclass, jlong handle) {
    delete reinterpret_cast<Session *>(handle);
}
