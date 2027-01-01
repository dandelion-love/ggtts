package dev.ggtts.fold8;

import org.json.*;

import java.util.*;
import java.util.regex.*;

/** Only an explicit attribution immediately before the current quote can bypass inference. */
final class Hybrid {
    static final Pattern TAG =
            Pattern.compile(
                    "(?:^|[。！？；，」])(阿明|阿晴|阿德)(怒喝|怒吼|嬲到拍枱|火滾|喊住|哭住|哽咽|含住眼淚|驚到震|嚇到震|戰戰兢兢|平靜|淡淡|照常)(?:噉|咁|住)?(?:講|話|答|問|叫道)?：$");

    static Fixtures.Emotion cue(Fixtures.Case c) {
        Matcher m = TAG.matcher(c.context);
        if (!c.target.startsWith("「") || !m.find()) return null;
        String t = m.group(2);
        if (t.matches("怒喝|怒吼|嬲到拍枱|火滾")) return Fixtures.Emotion.angry;
        if (t.matches("喊住|哭住|哽咽|含住眼淚")) return Fixtures.Emotion.sad;
        if (t.matches("驚到震|嚇到震|戰戰兢兢")) return Fixtures.Emotion.fear;
        return Fixtures.Emotion.neutral;
    }

    static Fixtures.Decision emotion(Fixtures.Emotion e) {
        return new Fixtures.Decision(null, e, null, null, null, null, null);
    }

    final Map<String, Fixtures.Decision> control = new LinkedHashMap<>();
    int calls;
    double decisionMs;

    static JSONObject score(Fixtures f, Map<String, Fixtures.Decision> decisions)
            throws JSONException {
        JSONObject j = f.score(decisions);
        j.remove("speaker_accuracy");
        j.remove("speaker_correct");
        return j;
    }

    void step(Run run, Engine engine, boolean baseline, java.util.function.LongSupplier pss)
            throws JSONException {
        Fixtures.Case c = run.cases.get(run.rows.length());
        JSONObject m = new JSONObject();
        long start = System.nanoTime();
        Fixtures.Emotion tag = cue(c);
        boolean useModel = baseline || tag == null;
        Fixtures.Decision d = useModel ? engine.infer(c, m, 0) : emotion(tag);
        double elapsed = (System.nanoTime() - start) / 1e6;
        decisionMs += elapsed;
        if (useModel) calls++;
        Fixtures.Emotion rule = tag == null ? Fixtures.Emotion.neutral : tag;
        control.put(c.id, emotion(rule));
        m.put("route", useModel ? "model" : "tag")
                .put("tag_control", rule.name())
                .put("emotion", d.emotion.name())
                .put("inference_ms", elapsed);
        run.record(d, m, pss.getAsLong());
        run.report
                .put("model_calls", calls)
                .put("skipped", run.rows.length() - calls)
                .put("decision_ms", decisionMs);
        if (run.rows.length() == run.cases.size())
            run.report
                    .put("tag_control", score(run.suite, control))
                    .put("predicted", score(run.suite, run.predicted));
    }
}
