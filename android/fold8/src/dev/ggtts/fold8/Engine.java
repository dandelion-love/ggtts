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

    public void close() {
        if (handle != 0) {
            close(handle);
            handle = 0;
        }
    }
}
