#pragma once

#include <atomic>
#include <string>

namespace fold8 {

// The caller initializes the llama backend and serializes use and destruction.
// cancel, if set, must outlive the handle and may be set from another thread.
struct DecisionModel;
DecisionModel *open_decision(const std::string &path, int threads, std::atomic_bool *cancel);
std::string infer_decision(DecisionModel *model, const std::string &context, const std::string &target,
                           int version = 0, bool single = false);
void close_decision(DecisionModel *model);

} // namespace fold8
