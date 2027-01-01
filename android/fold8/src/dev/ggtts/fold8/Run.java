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
    final JSONArray rows = new JSONArray();

    Run(Fixtures suite, boolean smoke, String revision, String hash) throws JSONException {
        this.suite = suite;
        cases = suite.cases(smoke);
        if (cases.isEmpty()) throw new IllegalArgumentException("Empty profile");
        report.put("schema", "ggtts-fold-controls/1")
                .put("id", UUID.randomUUID().toString())
                .put("mode", smoke ? "smoke" : "full")
                .put("status", "running")
                .put("source", revision)
                .put("fixture_sha256", hash)
                .put("expected", cases.size())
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

    static JSONObject recover(String saved) throws JSONException {
        JSONObject j = new JSONObject(saved);
        if ("running".equals(j.optString("status"))) j.put("status", "interrupted");
        return j;
    }
}
