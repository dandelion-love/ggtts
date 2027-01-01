package dev.ggtts.fold8;

import org.json.*;

import java.util.*;

/** One worker owns a run. Only serialized checkpoints cross threads. */
final class Run {
    final JSONObject report = new JSONObject();
    final Fixtures suite;
    final List<Fixtures.Case> cases;
    final Map<String, Fixtures.Decision> rules = new LinkedHashMap<>();
    final Map<String, Fixtures.Decision> neutral = new LinkedHashMap<>();
    final Map<String, Fixtures.Decision> predicted = new LinkedHashMap<>();
    final List<Double> times = new ArrayList<>();
    int validDescriptions;
    long sampledPeak;
    final JSONArray rows = new JSONArray();

    Run(Fixtures suite, boolean smoke, String revision, String hash) throws JSONException {
        this(suite, smoke, revision, hash, suite.cases(smoke).size());
    }

    Run(Direction direction, String revision, String hash) throws JSONException {
        this(null, false, revision, hash, direction.lines.size());
    }

    private Run(Fixtures suite, boolean smoke, String revision, String hash, int expected)
            throws JSONException {
        this.suite = suite;
        cases = suite == null ? Collections.emptyList() : suite.cases(smoke);
        if (expected == 0) throw new IllegalArgumentException("Empty profile");
        report.put("schema", suite == null ? Direction.SCHEMA : "ggtts-fold-controls/1")
                .put("id", UUID.randomUUID().toString())
                .put("mode", smoke ? "smoke" : "full")
                .put("status", "running")
                .put("source", revision)
                .put("fixture_sha256", hash)
                .put("expected", expected)
                .put("rows", rows);
    }

    void step() throws JSONException {
        if (!report.getString("status").equals("running")) throw new IllegalStateException();
        Fixtures.Case c = cases.get(rows.length());
        if (rules.containsKey(c.id)) throw new IllegalStateException("Repeated case");
        Fixtures.Decision r = Fixtures.ruleControl(c), n = Fixtures.neutralControl(c);
        rules.put(c.id, r);
        neutral.put(c.id, n);
        rows.put(
                new JSONObject()
                        .put("id", c.id)
                        .put("rule", r.emotion.name())
                        .put("neutral", n.emotion.name()));
        if (rows.length() == cases.size()) {
            report.put("rule", suite.score(rules))
                    .put("neutral", suite.score(neutral))
                    .put("status", "complete");
        }
    }

    void record(Fixtures.Decision d, JSONObject metrics, long pssKiB) throws JSONException {
        int index = rows.length();
        String id = cases.get(index).id;
        predicted.put(id, d);
        times.add(metrics.getDouble("inference_ms"));
        if (metrics.optBoolean("valid_description")) validDescriptions++;
        sampledPeak = Math.max(sampledPeak, pssKiB);
        report.put("max_case_end_pss_kib", sampledPeak);
        step();
        JSONObject row = rows.getJSONObject(index);
        for (Iterator<String> it = metrics.keys(); it.hasNext(); ) {
            String key = it.next();
            row.put(key, metrics.get(key));
        }
        if (rows.length() == cases.size()) {
            Collections.sort(times);
            int n = times.size();
            report.put("predicted", suite.score(predicted))
                    .put("median_ms", (times.get((n - 1) / 2) + times.get(n / 2)) / 2);
            if (metrics.has("valid_description"))
                report.put("valid_descriptions", validDescriptions);
        }
    }

    static JSONObject recover(String saved) throws JSONException {
        JSONObject j = new JSONObject(saved);
        if ("running".equals(j.optString("status"))) j.put("status", "interrupted");
        return j;
    }
}
