#include "decision.h"
#include "llama-ext.h"
#include "nlohmann/json.hpp"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <memory>
#include <stdexcept>
#include <utility>
#include <vector>

namespace fold8 {
namespace {
using Json = nlohmann::json;
using Tokens = std::vector<llama_token>;
using Clock = std::chrono::steady_clock;
constexpr int token_limit = 1024;
struct Question {
    std::string name, instruction;
    std::vector<std::pair<std::string, std::string>> choices;
};

// Order is part of the benchmark. No input case IDs, expected labels or model
// answers from preceding cases are available to this adapter.
const Question questions[] = {
    {"emotion",
     "Which delivery fits the Cantonese target, considering the context?",
     {{"neutral", "ordinary or composed"},
      {"sad", "sad or grieving"},
      {"angry", "angry or furious"},
      {"fear", "frightened"},
      {"abstain", "unclear"}}},
    {"speaker",
     "Who speaks the target?",
     {{"narrator", "narration"},
      {"ming", "阿明"},
      {"ching", "阿晴"},
      {"tak", "阿德"},
      {"unknown", "unclear"}}},
    {"pace",
     "How fast should the target be read?",
     {{"slow", "slowly"}, {"normal", "normal pace"}, {"fast", "quickly"}}},
    {"volume",
     "How loudly should the target be read?",
     {{"quiet", "softly"}, {"normal", "ordinary volume"}, {"loud", "loudly"}}},
    {"intensity",
     "How strong is the target speaker's emotion?",
     {{"low", "weak"}, {"medium", "moderate"}, {"high", "strong"}}},
};
constexpr int n_questions = sizeof(questions) / sizeof(questions[0]);

// Keep the original speaker, pace and volume questions for comparability.
const Question direction[] = {
    {"pause", "Before the target, how should an audiobook narrator connect it to the context?",
     {{"short", "immediate continuation or interruption"},
      {"normal", "ordinary sentence break"},
      {"long", "dramatic silence or scene transition"}}},
    questions[1], questions[2], questions[3],
    {"intent", "What is the main function of the target in this scene?",
     {{"tell", "statement or narration"}, {"ask", "asking for information"},
      {"urge", "command or request"}}},
};
static_assert(sizeof(direction) == sizeof(questions));
const Question &task(int version, int i) {
    return version == 8 ? direction[i] : questions[i];
}

bool cancelled(void *data) { return data && static_cast<std::atomic_bool *>(data)->load(); }

void check(bool ok, const char *message) {
    if (!ok)
        throw std::runtime_error(message);
}

std::string metadata(const llama_model *model, const std::string &key) {
    char value[128];
    int n = llama_model_meta_val_str(model, key.c_str(), value, sizeof(value));
    return n > 0 && n < int(sizeof(value)) ? std::string(value) : "";
}

Tokens tokenize(const llama_vocab *vocab, const std::string &text, bool special = true) {
    Tokens ids(token_limit);
    int n =
        llama_tokenize(vocab, text.data(), int(text.size()), ids.data(), token_limit, false, special);
    check(n > 0, "d1 tokenization failed or prompt too long");
    ids.resize(n);
    return ids;
}

void append(Tokens &to, const Tokens &from) { to.insert(to.end(), from.begin(), from.end()); }

struct Prompt {
    Tokens tokens;
    std::vector<int> positions;
    std::vector<int> scopes;
    std::vector<std::vector<int>> outputs;
};

// Matches the text-only choice path of llama.cpp tools/server/server-decision.cpp
// fill_task_d1omni, with the templates from conversion/lfm2.py. The 600M
// bidirectional encoder masks attention and short convolutions by sequence.
// Different 600M questions are independent encoder sequences. Only the
// emotion sequence receives demonstrations. Never multiply them by five.
Question emotion_question(int version) {
    if (!version)
        return questions[0];
    Question q{"emotion",
               "只判斷目標句的朗讀情緒。旁白保持平靜，注意否定詞和當前講者。",
               {{"neutral", "平靜、普通或旁白"},
                {"sad", "傷心、哀痛"},
                {"angry", "生氣、憤怒"},
                {"fear", "驚慌、害怕"},
                {"abstain", "無法判斷"}}};
    if (version == 2)
        q.instruction += "例如：低聲啜泣「佢走咗。」→sad；拍案大罵「出去！」→angry；嚇得發抖「有鬼！」→f"
                         "ear；並沒有發火「可以。」→neutral。";
    if (version == 3)
        q.choices = {{"neutral", "平靜、旁白、沒有發怒、笑着說"},
                     {"sad", "傷心、哭泣、落淚、懷念死者"},
                     {"angry", "憤怒、斥責、大罵、發脾氣"},
                     {"fear", "恐懼、發抖、遇到危險求救"},
                     {"abstain", "無法判斷"}};
    if (version >= 4 && version < 7) {
        q = questions[0];
        q.instruction = "What emotion does the speaker express in the target line? Use the preceding "
                        "stage direction. Narration is neutral. Ignore negated cues.";
        q.choices = {{"neutral", "calm or narrated"},
                     {"sad", "crying, sorrow, grief"},
                     {"angry", "anger, rage, scolding"},
                     {"fear", "panic, fright, terror"},
                     {"abstain", "ambiguous"}};
        if (version == 5)
            q.instruction += " Examples: 啜泣 → sad; 大罵 → angry; 嚇到震 → fear; 冇發火 → neutral.";
        if (version == 6)
            q.choices = {{"neutral", "calm, ordinary narration, 冇發怒"},
                         {"sad", "sad, 哭, 傷心, 眼淚"},
                         {"angry", "angry, 怒喝, 發火"},
                         {"fear", "scared, 驚, 嚇到震"},
                         {"abstain", "unclear"}};
    }
    if (version == 7) {
        q = questions[0];
        q.instruction = "What emotion is the target speaker expressing?";
    }
    return q;
}
// Translate stage directions for this English classifier. Ignore earlier
// quotations and distinguish narrative targets from the adjacent dialogue.
std::string stage_note(std::string context, const std::string &target) {
    if (target.find("「") != 0)
        return "The target is plain narration.";
    const auto end = context.rfind("」");
    if (end != std::string::npos)
        context.erase(0, end + std::string("」").size());
    for (const auto &entry : std::vector<std::pair<std::string, std::string>>{
             {"冇怒喝", "speaks without raising their voice"},
             {"沒有發火", "speaks calmly"},
             {"怒喝", "shouts angrily"},
             {"哭", "is crying"},
             {"眼淚", "is in tears"},
             {"流淚", "is weeping"},
             {"驚", "is frightened"},
             {"嚇", "is terrified"},
             {"發火", "loses their temper"},
             {"嬲", "is furious"},
             {"冷笑", "sneers"},
             {"笑住", "is smiling"}}) {
        if (context.find(entry.first) != std::string::npos)
            return "The speaker " + entry.second + ".";
    }
    return "";
}
Prompt omni_prompt(const llama_vocab *vocab, const std::string &state, int version, bool single,
                   const std::string &note, const Question *custom) {
    Prompt p;
    Tokens prefix = tokenize(vocab, "<|startoftext|><|reserved_7|>");
    append(prefix, tokenize(vocab, state, false));
    for (int i = 0; i < (single ? 1 : n_questions); ++i) {
        auto q = custom ? *custom : (i == 0 && version != 8 ? emotion_question(version) : task(version, i));
        if (i == 0 && !note.empty())
            q.instruction = note + " " + q.instruction;
        const int n = int(q.choices.size());
        const int budget = std::max(96, 24 * n + 32);
        Tokens seq = prefix;
        auto question = tokenize(vocab, "<|reserved_8|>" + q.instruction);
        check(int(question.size()) <= budget, "d1 question exceeds budget");
        append(seq, question);
        p.outputs.emplace_back();
        for (const auto &option : q.choices) {
            append(seq, tokenize(vocab, "<|reserved_9|><|mask|>"));
            check(seq.back() == llama_vocab_mask(vocab), "d1 missing choice mask");
            p.outputs.back().push_back(int(p.tokens.size() + seq.size() - 1));
            auto text = tokenize(vocab, " " + option.first + ": " + option.second);
            check(int(text.size()) <= (budget - 3 * n) / n, "d1 choice exceeds budget");
            append(seq, text);
            append(seq, tokenize(vocab, "<|reserved_10|>"));
        }
        append(seq, tokenize(vocab, "<|reserved_11|>"));
        for (int j = 0; j < int(seq.size()); ++j)
            p.positions.push_back(j);
        append(p.tokens, seq);
    }
    return p;
}

// LFM3 d1 uses one sequence. Each question can see the common prefix and
// its own attention scope. Read letter logits at the end of each question.
Prompt packed_prompt(const llama_vocab *vocab, const std::string &state) {
    Prompt p;
    const std::string prefix = "<|startoftext|><|im_start|>user\n" + state + "\n\n\nQUESTION:\n";
    for (int i = 0; i < n_questions; ++i) {
        const auto &q = questions[i];
        std::string suffix = q.instruction + "\n\nOptions:\n";
        char code = 'A';
        for (const auto &option : q.choices) {
            suffix += code++;
            suffix += " " + option.second + "\n";
        }
        suffix += "\nReply with the option code only.<|im_end|>\n<|im_start|>assistant\n<think></think>";
        if (i == 0) {
            p.tokens = tokenize(vocab, prefix + suffix);
            const auto tail = tokenize(vocab, suffix);
            check(p.tokens.size() > tail.size() &&
                      std::equal(tail.rbegin(), tail.rend(), p.tokens.rbegin()),
                  "d1 prompt boundary");
            p.scopes.resize(p.tokens.size() - tail.size(), 0);
        } else {
            append(p.tokens, tokenize(vocab, "QUESTION:\n" + suffix));
        }
        p.scopes.resize(p.tokens.size(), i + 1);
        p.outputs.push_back({int(p.tokens.size() - 1)});
    }
    for (int i = 0; i < int(p.tokens.size()); ++i)
        p.positions.push_back(i);
    return p;
}

std::vector<double> softmax(const std::vector<double> &scores, double temperature) {
    for (double x : scores)
        check(std::isfinite(x), "d1 nonfinite logits");
    const double high = *std::max_element(scores.begin(), scores.end());
    double total = 0;
    std::vector<double> probs;
    for (double x : scores) {
        probs.push_back(std::exp((x - high) / temperature));
        total += probs.back();
    }
    for (double &p : probs)
        p /= total;
    return probs;
}
} // namespace

struct DecisionModel {
    std::unique_ptr<llama_model, decltype(&llama_model_free)> model{nullptr, llama_model_free};
    std::unique_ptr<llama_context, decltype(&llama_free)> ctx{nullptr, llama_free};
    std::atomic_bool *cancel = nullptr;
    bool omni = false;
    double temperature = 1;
    std::vector<Tokens> labels;
};

DecisionModel *open_decision(const std::string &path, int threads, std::atomic_bool *cancel) {
    check(threads >= 1 && threads <= 16, "d1 invalid CPU thread count");
    check(!cancelled(cancel), "cancelled");
    auto d = std::make_unique<DecisionModel>();
    d->cancel = cancel;
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = 0;
    mp.progress_callback_user_data = cancel;
    mp.progress_callback = [](float, void *data) { return !cancelled(data); };
    d->model.reset(llama_model_load_from_file(path.c_str(), mp));
    check(!cancelled(cancel), "cancelled");
    const auto *model = d->model.get();
    check(model, "d1 load failed");
    const auto prefix = metadata(model, "general.architecture") + ".decision.";
    const auto type = metadata(model, prefix + "type");
    d->omni = type == "lfm2-d1-omni";
    check(d->omni || type == "lfm3-d1", "unsupported d1 decision architecture");
    check(llama_model_chat_template(model, "systemone"), "missing d1 template");
    // Each choice has three to five options.
    auto temp = metadata(model, prefix + "temperature.choice.3_5");
    if (temp.empty())
        temp = metadata(model, prefix + "temperature.choice");
    if (!temp.empty())
        d->temperature = std::stof(temp);
    check(std::isfinite(d->temperature) && d->temperature > 0, "invalid d1 temperature");
    if (!d->omni) {
        const auto *vocab = llama_model_get_vocab(model);
        for (char c = 'A'; c <= 'E'; ++c) {
            const std::string label(1, c);
            auto ids = tokenize(vocab, label, false);
            check(ids.size() == 1, "d1 letter is not a single token");
            auto spaced = tokenize(vocab, " " + label, false);
            if (spaced.size() == 1 && spaced != ids)
                append(ids, spaced);
            d->labels.push_back(ids);
        }
    }
    auto cp = llama_context_default_params();
    cp.n_threads = cp.n_threads_batch = threads;
    cp.n_ctx = cp.n_batch = cp.n_ubatch = token_limit;
    cp.n_seq_max = d->omni ? n_questions : 1;
    cp.n_outputs_max = cp.n_outputs_max_per_seq = d->omni ? token_limit : n_questions;
    cp.embeddings = d->omni;
    cp.pooling_type = LLAMA_POOLING_TYPE_NONE;
    cp.abort_callback = cancelled;
    cp.abort_callback_data = cancel;
    d->ctx.reset(llama_init_from_model(d->model.get(), cp));
    check(!cancelled(cancel), "cancelled");
    check(d->ctx && !llama_get_causal_attn(d->ctx.get()), "d1 requires a non-causal context");
    return d.release();
}

static std::string infer_impl(DecisionModel *d, const std::string &context, const std::string &target,
                           int version, bool single, const Question *custom) {
    check(d && !cancelled(d->cancel), "cancelled");
    check(!target.empty() && context.size() + target.size() <= 4096, "invalid d1 input size");
    const std::string state = "Context: " + context + "\nTarget: " + target;
    check(state.find("<|") == std::string::npos && state.find("<think>") == std::string::npos &&
              state.find("</think>") == std::string::npos,
          "reserved d1 input token");
    auto *ctx = d->ctx.get();
    auto *vocab = llama_model_get_vocab(d->model.get());
    check(version >= 0 && version <= 8 && (version != 8 || !single) && (d->omni || (!version && !single)), "unsupported prompt");
    auto p = d->omni ? omni_prompt(vocab, state, version, single,
                                   version == 7 ? stage_note(context, target) : "", custom)
                     : packed_prompt(vocab, state);
    check(p.tokens.size() <= llama_n_ubatch(ctx), "d1 prompt exceeds single batch");
    std::unique_ptr<llama_batch_ext, decltype(&llama_batch_ext_free)> batch(llama_batch_ext_init(ctx),
                                                                            llama_batch_ext_free);
    check(bool(batch), "d1 batch allocation failed");
    int seq = 0;
    for (int i = 0; i < int(p.tokens.size()); ++i) {
        if (i && !p.positions[i])
            ++seq;
        auto *b = batch.get();
        check(llama_batch_ext_add_token(b, seq, p.tokens[i]) == i &&
                  llama_batch_ext_set_pos(b, i, &p.positions[i]),
              "d1 batch input failed");
        if (!d->omni)
            check(llama_batch_ext_set_attn_scope(b, i, p.scopes[i]), "d1 scope failed");
    }
    for (const auto &outputs : p.outputs) {
        for (int index : outputs) {
            check(llama_batch_ext_set_output_logits(batch.get(), index, true), "d1 output index failed");
        }
    }

    check(!cancelled(d->cancel), "cancelled");
    const auto start = Clock::now();
    const int status = llama_process(ctx, LLAMA_PROCESS_TYPE_DECODE, batch.get());
    llama_synchronize(ctx);
    const double elapsed = std::chrono::duration<double, std::milli>(Clock::now() - start).count();
    check(!cancelled(d->cancel), "cancelled");
    check(status == 0, "d1 forward pass failed");

    Json decision, probabilities;
    for (int i = 0; i < (single ? 1 : n_questions); ++i) {
        const auto &q = custom ? *custom : task(version, i);
        std::vector<double> scores;
        if (d->omni) {
            for (int output : p.outputs[i]) {
                const float *row = llama_get_embeddings_ith(ctx, output);
                check(row, "missing d1 choice score");
                scores.push_back(row[0]); // choice column of [choice,score,noul]
            }
        } else {
            const float *row = llama_get_logits_ith(ctx, p.outputs[i][0]);
            check(row, "missing d1 letter scores");
            for (size_t j = 0; j < q.choices.size(); ++j) {
                const auto &group = d->labels.at(j);
                scores.push_back(std::max(row[group.front()], row[group.back()]));
            }
        }
        const auto probs = softmax(scores, d->temperature);
        const auto best = std::max_element(probs.begin(), probs.end());
        const int index = int(best - probs.begin());
        const auto &key = q.choices.at(index).first;
        for (size_t j = 0; j < probs.size(); ++j)
            probabilities[q.name][q.choices[j].first] = probs[j];
        if (q.name == "emotion") {
            decision["emotion"] = key;
            const double uniform = 1.0 / probs.size();
            decision["confidence"] = d->omni ? std::max(0.0, (*best - uniform) / (1 - uniform)) : *best;
        } else if (q.name == "speaker") {
            if (key != "unknown")
                decision["speaker"] = index == 0 ? "narrator" : q.choices[index].second;
        } else if (q.name == "intensity") {
            decision["intensity"] = index * 0.5;
        } else {
            decision[q.name] = key;
        }
    }
    return Json{{"decision", decision},
                {"input_tokens", p.tokens.size()},
                {"forward_ms", elapsed},
                {"probabilities", probabilities}}
        .dump();
}

std::string infer_decision(DecisionModel *d, const std::string &context, const std::string &target,
                           int version, bool single) {
    return infer_impl(d, context, target, version, single, nullptr);
}

#ifdef FOLD_HOST_EVAL
std::string eval_choice(DecisionModel *d, const std::string &line) {
    auto in = Json::parse(line);
    Question q{"answer", in.at("instruction").get<std::string>(), {}};
    for (const auto &label : in.at("options"))
        q.choices.emplace_back(std::to_string(q.choices.size()), label.get<std::string>());
    check(q.choices.size() >= 2 && q.choices.size() <= 20, "invalid option count");
    return infer_impl(d, in.at("context"), in.at("target"), 0, true, &q);
}
#endif

void close_decision(DecisionModel *model) { delete model; }

} // namespace fold8
