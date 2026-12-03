#ifndef GGTTS_BUFFER_COUNTERS_H
#define GGTTS_BUFFER_COUNTERS_H

#include <atomic>
#include <cstdint>
#include <limits>

// One audio callback thread writes. Readers never block it: at most eight
// snapshot attempts; all fields are atomics and seq_cst gives a coherent cut.
class GgttsBufferCounters {
public:
    static constexpr unsigned kFields = 5;
    void reset() {
        sequence_.store(0);
        for (unsigned i = 0; i < kFields; ++i) {
            local_[i] = 0;
            published_[i].store(0);
        }
        previousGate_ = false;
    }
    void record(bool gate, uint32_t frames, uint32_t delivered, bool active) {
        bool changed = false;
        if (gate != previousGate_) {
            add(gate ? 0 : 1, 1);
            previousGate_ = gate;
            changed = true;
        }
        if (active && gate && frames) {
            add(2, frames);
            changed = true;
        } else if (active && !gate && delivered < frames) {
            add(3, frames - delivered);
            changed = true;
        }
        if (!changed) return;
        sequence_.fetch_add(1);
        for (unsigned i = 0; i < kFields; ++i) published_[i].store(local_[i]);
        sequence_.fetch_add(1);
    }
    bool snapshot(uint32_t* out) const {
        uint32_t values[kFields];
        for (unsigned attempt = 0; attempt < 8; ++attempt) {
            const uint32_t before = sequence_.load();
            if (before & 1u) continue;
            for (unsigned i = 0; i < kFields; ++i) values[i] = published_[i].load();
            const uint32_t after = sequence_.load();
            if (before == after) {
                for (unsigned i = 0; i < kFields; ++i) out[i] = values[i];
                return true;
            }
        }
        return false;
    }
private:
    void add(unsigned field, uint32_t amount) {
        const uint32_t maximum = std::numeric_limits<uint32_t>::max();
        if (amount >= maximum - local_[field]) {
            local_[field] = maximum;
            local_[4] |= (1u << field);
        } else {
            local_[field] += amount;
        }
    }
    uint32_t local_[kFields] = {};
    bool previousGate_ = false;
    mutable std::atomic<uint32_t> sequence_{0};
    std::atomic<uint32_t> published_[kFields]{};
};
#endif
