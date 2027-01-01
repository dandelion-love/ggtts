package dev.ggtts.fold8;

import org.json.*;

import java.util.*;

/** Four emotion-only predictions on identical text. Rotate first position across cases. */
final class PromptTrial {
    static final int[] ARMS = {0, 4, 5, 7};
    static final String[] LABELS = {"Original", "Focused", "Four examples", "Cue translation"};
    private final Map<Integer, Map<String, Fixtures.Decision>> answers = new LinkedHashMap<>();
    private final Map<Integer, List<Double>> timings = new HashMap<>();

    PromptTrial() {
        for (int arm : ARMS) {
            answers.put(arm, new LinkedHashMap<>());
            timings.put(arm, new ArrayList<>());
        }
    }

    static int arm(int row, int position) {
        return ARMS[(position + row) % ARMS.length];
    }

    void record(Run run, JSONObject metrics, long pss) throws JSONException {
        int i = run.rows.length();
        Fixtures.Case c = run.cases.get(i);
        for (int arm : ARMS) {
            JSONObject m = metrics.getJSONObject(Integer.toString(arm));
            Fixtures.Decision d =
                    new Fixtures.Decision(
                            null,
                            Fixtures.Emotion.valueOf(m.getString("emotion")),
                            null,
                            null,
                            null,
                            null,
                            null);
            answers.get(arm).put(c.id, d);
            timings.get(arm).add(m.getDouble("inference_ms"));
        }
        run.step();
        run.rows.getJSONObject(i).put("arms", metrics).put("first_arm", arm(i, 0));
        run.sampledPeak = Math.max(run.sampledPeak, pss);
        run.report.put("max_case_end_pss_kib", run.sampledPeak);
        if (i + 1 != run.cases.size()) return;
        JSONObject summary = new JSONObject();
        for (int arm : ARMS) {
            JSONObject score = run.suite.score(answers.get(arm));
            score.remove("speaker_correct");
            score.remove("speaker_accuracy");
            List<Double> t = timings.get(arm);
            Collections.sort(t);
            score.put("median_ms", (t.get((t.size() - 1) / 2) + t.get(t.size() / 2)) / 2);
            summary.put(Integer.toString(arm), score);
        }
        run.report.put("comparison", summary);
    }
}
