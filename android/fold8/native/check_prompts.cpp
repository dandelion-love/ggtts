#include "decision.h"
#include "llama.h"
#include <iostream>
#include <memory>

int main(int argc, char **argv) {
    if (argc < 3)
        return 2;
    llama_backend_init();
    std::atomic_bool cancel(false);
    std::unique_ptr<fold8::DecisionModel, decltype(&fold8::close_decision)> model(
        fold8::open_decision(argv[1], 4, &cancel), fold8::close_decision);
    std::string id, context, target;
    while (std::getline(std::cin, id, '\t') && std::getline(std::cin, context, '\t') &&
           std::getline(std::cin, target)) {
        for (int i = 2; i < argc; i++) {
            int version = std::stoi(argv[i]);
            auto reply = fold8::infer_decision(model.get(), context, target, version % 10, version < 10);
            std::cout << id << '\t' << version << '\t' << reply << std::endl;
        }
    }
}
