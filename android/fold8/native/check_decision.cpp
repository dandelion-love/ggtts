#include "decision.h"
#include "llama.h"

#include <iostream>
#include <memory>
#include <stdexcept>

int main(int argc, char **argv) {
    if (argc < 2)
        return 2;
    llama_backend_init();
    int status = 0;
    try {
        std::atomic_bool cancel(false);
        std::unique_ptr<fold8::DecisionModel, decltype(&fold8::close_decision)> model(
            fold8::open_decision(argv[1], argc > 2 ? std::stoi(argv[2]) : 2, &cancel),
            fold8::close_decision);
        std::cout << fold8::infer_decision(model.get(), "阿明問：「一齊去食飯？」阿晴答：", "「好呀」")
                  << std::endl;
        std::cout << fold8::infer_decision(model.get(), "阿晴哭住講：", "「我真係好掛住婆婆。」")
                  << std::endl;
        cancel.store(true);
        bool stopped = false;
        try {
            fold8::infer_decision(model.get(), "阿明話：", "「喂。」");
        } catch (const std::runtime_error &e) {
            stopped = std::string(e.what()) == "cancelled";
        }
        if (!stopped)
            throw std::runtime_error("did not honor cancellation");
    } catch (const std::exception &e) {
        std::cerr << "d1 smoke test: " << e.what() << std::endl;
        status = 1;
    }
    llama_backend_free();
    return status;
}
