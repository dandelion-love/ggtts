// Qwen3-TTS 12 Hz reference preparation. Only bundled weights reach the GGUF loader.
#include "pipeline-codec.h"
#include "speaker-encoder-extract.h"
#include <stdexcept>
#include <algorithm>
#include <string>

void qt_log(enum qt_log_level, const char *, ...) {}
void qt_set_error(const char *, ...) {}
void qt_throw(const char *msg, ...) { throw std::runtime_error(msg); }

namespace {
struct Encoder {
    BackendPair backend{};
    PipelineCodec codec{};
    ~Encoder() {
        pipeline_codec_free(&codec);
        if (backend.backend) ggml_backend_free(backend.backend);
    }
};
struct Speaker {
    GGUFModel model{};
    SpeakerEncoderWeights weights{};
    ~Speaker() {
        speaker_encoder_weights_free(&weights);
        if (model.gguf) gf_close(&model);
    }
};
}

extern "C" __attribute__((visibility("default")))
int prepare_voice(const char *dir, const float *pcm, int n, float *speakers, int32_t *codes) try {
    if (n < 24000 || n > 720000) return -1;
    Encoder e;
    e.backend.backend = cpu_backend_new(4);
    e.backend.cpu_backend = e.backend.backend;
    if (!e.backend.backend) return -2;
    auto &pc = e.codec;
    pc.backend = e.backend.backend;
    pc.bp = e.backend;
    pc.sched = backend_sched_new(e.backend, 4096);
    const std::string root = std::string(dir) + "/";
    if (!pc.sched || !gf_load(&pc.gguf, (root + "codec.gguf").c_str())) return -3;
    for (int width : {1024, 2048}) {
        Speaker s;
        std::vector<float> embedding;
        if (!gf_load(&s.model, (root + std::to_string(width) + ".gguf").c_str()) ||
            !speaker_encoder_weights_load(&s.weights, s.model, pc.backend) ||
            !s.weights.weight_buf || s.weights.enc_dim != width ||
            !speaker_encoder_extract(&s.weights, pc.sched, pcm, n, embedding) ||
            embedding.size() != (size_t)width) return -4;
        std::copy(embedding.begin(), embedding.end(), speakers);
        speakers += width;
    }
    const int frames = (n + 1919) / 1920;
    std::vector<float> padded(pcm, pcm + n);
    padded.resize(frames * 1920);
    auto result = pipeline_codec_encode(&pc, padded.data(), frames * 1920, nullptr);
    if (result.size() != (size_t)frames * 16) return -5;
    std::copy(result.begin(), result.end(), codes);
    return frames;
} catch (...) { return -6; }

#ifdef __ANDROID__
#include <jni.h>
extern "C" JNIEXPORT jint JNICALL
Java_dev_ggtts_ggtts_1app_VoiceEncoder_encode(JNIEnv *env, jobject, jstring dir,
        jfloatArray samples, jfloatArray speakers, jintArray codes) {
    const int n = env->GetArrayLength(samples);
    if (n < 24000 || n > 720000 || env->GetArrayLength(speakers) != 3072 ||
        env->GetArrayLength(codes) != 6000) return -1;
    std::vector<float> pcm(n), embeddings(3072);
    std::vector<int32_t> frames(6000);
    env->GetFloatArrayRegion(samples, 0, n, pcm.data());
    auto path = env->GetStringUTFChars(dir, nullptr);
    if (!path) return -1;
    int count = prepare_voice(path, pcm.data(), n, embeddings.data(), frames.data());
    env->ReleaseStringUTFChars(dir, path);
    if (count > 0) {
        env->SetFloatArrayRegion(speakers, 0, 3072, embeddings.data());
        env->SetIntArrayRegion(codes, 0, 16 * count, frames.data());
    }
    return count;
}
#endif
