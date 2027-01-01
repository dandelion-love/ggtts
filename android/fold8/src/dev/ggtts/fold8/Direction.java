package dev.ggtts.fold8;

import org.json.*;

import java.util.*;
import java.util.regex.*;

final class Direction {
    static final String[] AXES = {"speaker", "pace", "volume", "pause", "intent"};
    static final String[] OPTIONS = {
        "ming|ching|tak|narrator|unknown",
        "normal|slow|fast",
        "normal|quiet|loud",
        "normal|short|long",
        "tell|ask|urge"
    };

    static String speaker(String name) {
        if (name == null) return "unknown";
        switch (name) {
            case "阿明":
                return "ming";
            case "阿晴":
                return "ching";
            case "阿德":
                return "tak";
            case "narrator":
                return name;
            default:
                return "unknown";
        }
    }

    static String[] rules(String context, String target) {
        String s = "narrator";
        String tail = context.substring(context.lastIndexOf("」") + 1);
        if (target.startsWith("「")) {
            Matcher m = Pattern.compile("阿[明晴德]").matcher(tail);
            s = m.find() ? speaker(m.group()) : "unknown";
        }
        String pace =
                tail.matches(".*(慢慢|逐個字|逐隻字).*")
                        ? "slow"
                        : tail.matches(".*(急急|即刻|趕).*") ? "fast" : "normal";
        String vol =
                tail.matches(".*(細聲|低聲|氣聲|壓低).*")
                        ? "quiet"
                        : tail.matches(".*(大聲|大嗌).*") ? "loud" : "normal";
        String pause =
                tail.matches(".*(沉默|靜咗|年後|日後|多年).*")
                        ? "long"
                        : tail.endsWith("，") || tail.contains("打斷") ? "short" : "normal";
        String intent =
                target.contains("？")
                        ? "ask"
                        : target.contains("！") || target.endsWith("啦。」") ? "urge" : "tell";
        return new String[] {s, pace, vol, pause, intent};
    }

    static final String SCHEMA = "ggtts-fold-direction/1";
    final List<String[]> lines = new ArrayList<>();

    Direction(String data) {
        for (String line : data.split("\\r?\\n")) {
            String[] f = line.split("\\t");
            int i = lines.size();
            if (f.length != 8
                    || !f[0].equals(String.format(Locale.US, "D%02d", i + 1))
                    || f[1].isEmpty()
                    || f[2].isEmpty()
                    || (i % 2 == 1 && !f[2].equals(lines.get(i - 1)[2])))
                throw new IllegalArgumentException("Invalid pair");
            for (int k = 0; k < AXES.length; k++)
                if (!f[k + 3].matches(OPTIONS[k]))
                    throw new IllegalArgumentException("Invalid reference");
            lines.add(f);
        }
        if (lines.size() != 24) throw new IllegalArgumentException("Incomplete direction fixture");
    }

    void record(Run run, JSONObject reply, long pss) throws JSONException {
        int index = run.rows.length();
        String[] f = lines.get(index), base = rules(f[1], f[2]);
        JSONObject decision = reply.getJSONObject("decision"),
                model = new JSONObject(),
                control = new JSONObject();
        for (int k = 0; k < AXES.length; k++) {
            String axis = AXES[k];
            String value = k == 0 ? speaker(decision.optString(axis)) : decision.getString(axis);
            if (!value.matches(OPTIONS[k])) throw new JSONException("Invalid direction");
            model.put(axis, value);
            control.put(axis, base[k]);
        }
        run.rows.put(
                new JSONObject()
                        .put("id", f[0])
                        .put("model", model)
                        .put("rules", control)
                        .put("forward_ms", reply.getDouble("forward_ms"))
                        .put("input_tokens", reply.getInt("input_tokens"))
                        .put("inference_ms", reply.getDouble("inference_ms")));
        run.sampledPeak = Math.max(run.sampledPeak, pss);
        run.report.put("max_case_end_pss_kib", run.sampledPeak);
        if (run.rows.length() == lines.size()) {
            JSONObject summary = new JSONObject();
            for (int k = 0; k < AXES.length; k++) {
                String axis = AXES[k];
                int changed = 0;
                JSONObject result = new JSONObject();
                for (String source : new String[] {"rules", "model"}) {
                    int correct = 0, pairs = 0;
                    boolean previous = false;
                    for (int r = 0; r < lines.size(); r++) {
                        String gold = lines.get(r)[k + 3];
                        boolean hit =
                                gold.equals(
                                        run.rows
                                                .getJSONObject(r)
                                                .getJSONObject(source)
                                                .getString(axis));
                        if (hit) correct++;
                        if (r % 2 == 1 && !gold.equals(lines.get(r - 1)[k + 3])) {
                            if (source.equals("rules")) changed++;
                            if (hit && previous) pairs++;
                        }
                        previous = hit;
                    }
                    result.put(source, correct).put(source + "_pairs", pairs);
                }
                summary.put(axis, result.put("changed_pairs", changed));
            }
            run.report.put("direction", summary).put("status", "complete");
        }
    }
}
