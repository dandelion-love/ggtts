package dev.ggtts.fold8;

import org.json.*;

import java.nio.charset.StandardCharsets;

/** Single-worker ownership. The UI thread may only change the cancellation flag. */
final class Engine implements AutoCloseable {
    static {
        System.loadLibrary("fold");
    }

    static native void signal(boolean stop);

    private static native long open(byte[] path, int kind, int threads);

    private static native byte[] predict(
            long handle, byte[] first, byte[] second, int limit, int prompt);

    private static native void close(long handle);

    private static byte[] bytes(String s) {
        return s.getBytes(StandardCharsets.UTF_8);
    }

    private long handle;
    final boolean decision;
    final int threads;

    Engine(ModelFile file, int threads) {
        this.threads = threads;
        decision = file.name.startsWith("d1-");
        handle =
                open(
                        bytes(file.target.getAbsolutePath()),
                        decision ? 0 : file.name.startsWith("MiniCPM") ? 2 : 1,
                        threads);
        if (handle == 0) throw new IllegalStateException("No model handle");
    }

    Fixtures.Decision infer(Fixtures.Case c, JSONObject metrics) throws JSONException {
        return infer(c, metrics, -1);
    }

    Fixtures.Decision infer(Fixtures.Case c, JSONObject metrics, int prompt) throws JSONException {
        if (handle == 0) throw new IllegalStateException("Closed");
        if (!decision && prompt >= 0)
            throw new IllegalArgumentException("Only d1 supports choice tests");
        long start = System.nanoTime();
        byte[] raw =
                decision
                        ? predict(handle, bytes(c.context), bytes(c.target), 0, prompt)
                        : predict(
                                handle,
                                bytes(Generation.prompt(c)),
                                bytes(Generation.GRAMMAR),
                                Generation.MAX_TOKENS,
                                -1);
        JSONObject reply = new JSONObject(new String(raw, StandardCharsets.UTF_8));
        metrics.put("input_tokens", reply.getInt("input_tokens"));
        Fixtures.Decision d;
        if (decision) {
            metrics.put("forward_ms", reply.getDouble("forward_ms"));
            d = Fixtures.Decision.fromJson(reply.getJSONObject("decision"));
            if (d.confidence != null) metrics.put("confidence", d.confidence);
        } else {
            for (String key :
                    new String[] {
                        "output_tokens", "truncated", "prefill_ms", "first_token_ms", "decode_ms"
                    }) metrics.put(key, reply.get(key));
            try {
                d = Generation.parse(reply.getString("text"));
                metrics.put("valid_description", true);
            } catch (IllegalArgumentException invalid) {
                metrics.put("valid_description", false);
                d =
                        new Fixtures.Decision(
                                null, Fixtures.Emotion.abstain, null, null, null, null, null);
            }
        }
        metrics.put("inference_ms", (System.nanoTime() - start) / 1e6);
        metrics.put("emotion", d.emotion.name());
        if (d.pace != null) metrics.put("pace", d.pace.name());
        if (d.volume != null) metrics.put("volume", d.volume.name());
        if (d.intensity != null) metrics.put("intensity", d.intensity);
        return d;
    }

    // Original fictional cast for the preparation benchmark. Never derive identity from gold
    // labels.
    static final String[] CAST = {"阿明", "阿晴", "阿德"};
    private static final String[] NOTES = {"沉穩嘅電台主持，講解天氣。", "爽朗嘅導賞員，帶團行山。", "慢條斯理嘅老店東，介紹茶葉。"};

    static String profilePrompt(int i) {
        return "為粵語有聲書角色"
                + CAST[i]
                + "設計固定聲線。"
                + NOTES[i]
                + "只描述音色、音高同共鳴，唔好寫人名、對白、情緒或指令。只輸出二至二十四個繁體中文字。";
    }

    String profile(int i) throws JSONException {
        if (decision || handle == 0) throw new IllegalStateException();
        String grammar = "root ::= [一-鿿][一-鿿，、。]{1,23}\n";
        JSONObject reply =
                new JSONObject(
                        new String(
                                predict(
                                        handle,
                                        bytes(profilePrompt(i)),
                                        bytes(grammar),
                                        Generation.MAX_TOKENS,
                                        -1),
                                StandardCharsets.UTF_8));
        if (reply.getBoolean("truncated")) throw new IllegalArgumentException("Incomplete profile");
        return Generation.parse(CAST[i] + "|neutral|normal|normal|" + reply.getString("text"))
                .description;
    }

    public void close() {
        if (handle != 0) {
            close(handle);
            handle = 0;
        }
    }
}
