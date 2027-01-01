#include "decision.h"
#include "llama.h"
#include <iostream>
#include <memory>

namespace fold8 {
std::string eval_choice(DecisionModel *, const std::string &);
}

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    llama_backend_init();
    std::atomic_bool stop(false);
    std::unique_ptr<fold8::DecisionModel, decltype(&fold8::close_decision)> model(
        fold8::open_decision(argv[1], std::stoi(argv[2]), &stop), fold8::close_decision);
    std::string line;
    while (std::getline(std::cin, line)) {
        try {
            std::cout << fold8::eval_choice(model.get(), line) << std::endl;
        } catch (const std::exception &e) {
            std::cerr << e.what() << std::endl;
            std::cout << "null" << std::endl;
        }
    }
}
