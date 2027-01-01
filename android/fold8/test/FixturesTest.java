package dev.ggtts.fold8;

import dev.ggtts.fold8.Fixtures.Case;
import dev.ggtts.fold8.Fixtures.Decision;
import dev.ggtts.fold8.Fixtures.Emotion;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;

/** Run from android/fold8 with org.json on the host class path. */
public final class FixturesTest {
    private interface Attempt {
        void run() throws Exception;
    }

    private static void rejects(Attempt test) throws Exception {
        try {
            test.run();
        } catch (JSONException | IllegalArgumentException expected) {
            return;
        }
        throw new AssertionError("Accepted invalid input");
    }

    private static void check(boolean ok) {
        if (!ok) throw new AssertionError();
    }

    private static Decision label(Emotion emotion) {
        return new Decision(null, emotion, null, null, null, null, null);
    }

    public static void main(String[] args) throws Exception {
        String raw =
                new String(
                        Files.readAllBytes(Paths.get("assets/cantonese-v1.json")),
                        StandardCharsets.UTF_8);
        Fixtures suite = Fixtures.parse(raw);
        check(suite.cases(true).size() == 4);
        check(suite.cases(false).size() == 24);
        check(suite.tuningCases().size() == 8);
        JSONObject tamper = new JSONObject(raw);
        JSONArray cases = tamper.getJSONArray("cases");
        JSONObject first = cases.getJSONObject(0);
        cases.put(first);
        rejects(() -> Fixtures.parse(tamper.toString()));
        cases.remove(cases.length() - 1);
        String before = first.getString("context");
        first.put("context", "阿明");
        rejects(() -> Fixtures.parse(tamper.toString()));
        first.put("context", before);
        first.put("target", "「聽日去公園。」");
        rejects(() -> Fixtures.parse(tamper.toString()));
        first.put("target", "「聽朝九點開會。」");
        first.put("emotions", new JSONArray().put("angry"));
        rejects(() -> Fixtures.parse(tamper.toString()));

        Map<String, Decision> rules = new LinkedHashMap<>();
        Map<String, Decision> neutral = new LinkedHashMap<>();
        for (Case c : suite.cases(false)) {
            JSONObject prompt = c.prompt();
            check(prompt.length() == 3 && prompt.getJSONArray("speakers").length() == 4);
            check(prompt.getString("context").equals(c.context));
            check(prompt.getString("target").equals(c.target));
            check(!prompt.has("id") && !prompt.has("emotions") && !prompt.has("split"));
            rules.put(c.id, Fixtures.ruleControl(c));
            neutral.put(c.id, Fixtures.neutralControl(c));
            check(neutral.get(c.id).emotion == Emotion.neutral);
        }
        check(suite.cases(false).get(0).target.equals(suite.cases(false).get(4).target));
        check(rules.get("B02").emotion == Emotion.angry);
        check(rules.get("B03").emotion == Emotion.sad);
        check(rules.get("B04").emotion == Emotion.fear);
        check(rules.get("B06").speaker.equals("narrator"));
        check(rules.get("B06").emotion == Emotion.neutral);
        check(rules.get("B14").emotion == Emotion.neutral);
        check(rules.get("B18").speaker == null);
        Decision unspecified = Decision.fromJson(rules.get("B18").toJson());
        check(unspecified.confidence == null && unspecified.speaker == null);
        Decision directed =
                new Decision(
                        "阿明",
                        Emotion.sad,
                        0.5,
                        0.0,
                        Fixtures.Pace.slow,
                        Fixtures.Volume.quiet,
                        "細細聲講。");
        Decision copy = Decision.fromJson(new JSONObject(directed.toJson().toString()));
        check(copy.intensity == 0.5 && copy.confidence == 0.0 && copy.pace == Fixtures.Pace.slow);
        check(copy.volume == Fixtures.Volume.quiet && copy.description.equals("細細聲講。"));
        rejects(() -> new Decision("unknown", Emotion.sad, null, null, null, null, null));
        rejects(() -> new Decision(null, Emotion.sad, -1.0, null, null, null, null));
        rejects(() -> new Decision(null, Emotion.sad, null, Double.NaN, null, null, null));
        check(!Fixtures.validDescription("a\nb") && !Fixtures.validDescription("<s>"));
        check(!Fixtures.validDescription(String.join("", Collections.nCopies(81, "語"))));

        rejects(() -> Decision.fromJson(directed.toJson().put("confidence", "0.8")));
        rejects(() -> Decision.fromJson(directed.toJson().put("target", "rewrite")));
        JSONObject prose = Fixtures.scoreDescriptions(Arrays.asList("細細聲講。", null, 7, "<s>"));
        check(prose.getDouble("format_rate") == 0.5 && prose.getDouble("compliance_rate") == 0.25);
        check(!prose.toString().contains("細細聲講"));

        Map<String, Decision> sample = new LinkedHashMap<>();
        sample.put("B01", label(Emotion.angry));
        sample.put("B02", label(Emotion.angry));
        sample.put("B03", label(Emotion.sad));
        sample.put("B04", label(Emotion.abstain));
        sample.put("B05", label(Emotion.neutral));
        JSONObject m = suite.score(sample);
        // F1 = [0, 1, 2/3, 0], B05 contributes only to ambiguous agreement.
        check(Math.abs(m.getDouble("macro_f1") - 5.0 / 12) < 1e-10);
        check(m.getJSONObject("confusion").getJSONObject("fear").getInt("abstain") == 1);
        check(m.getDouble("false_intervention_rate") == 1 && m.getDouble("coverage") == 0.8);
        check(m.getDouble("ambiguous_agreement") == 1 && m.getDouble("speaker_accuracy") == 0);
        sample.put("A01", label(Emotion.neutral));
        rejects(() -> suite.score(sample));
        rejects(() -> suite.score(Collections.singletonMap("B99", directed)));
        check(suite.score(Collections.singletonMap("B05", directed)).isNull("macro_f1"));
        check(suite.score(Collections.emptyMap()).isNull("coverage"));
        check(suite.score(Collections.emptyMap()).isNull("false_intervention_rate"));
        check(suite.score(neutral).getDouble("macro_f1") == 0.1);
        System.out.println("Rule control: " + suite.score(rules));
        System.out.println("Neutral control: " + suite.score(neutral));
    }
}
