package dev.ggtts.fold8;

import org.json.*;

import java.nio.charset.StandardCharsets;
import java.nio.file.*;

public final class RunTest {
    public static void main(String[] args) throws Exception {
        Fixtures suite =
                Fixtures.parse(
                        new String(
                                Files.readAllBytes(Paths.get("assets/cantonese-v1.json")),
                                StandardCharsets.UTF_8));
        for (boolean smoke : new boolean[] {true, false}) {
            Run run = new Run(suite, smoke, "snapshot", "fixture-hash");
            int n = smoke ? 4 : 24;
            for (int i = 1; i <= n; i++) {
                run.step();
                JSONObject restored = Run.recover(run.report.toString());
                assert restored.getJSONArray("rows").length() == i;
                assert restored.getString("status").equals(i < n ? "interrupted" : "complete");
                assert restored.has("rule") == (i == n);
                assert !restored.toString().contains("target");
                assert !restored.toString().contains("description");
                if (i == n) assert restored.getJSONObject("rule").getInt("total") == n;
            }
            try {
                run.step();
                throw new AssertionError();
            } catch (IllegalStateException expected) {
            }
            System.out.println(
                    n + " cases: " + run.report.getJSONObject("rule").getDouble("macro_f1"));
        }
        Run predicted = new Run(suite, true, "snapshot", "hash");
        for (int i = 0; i < 4; i++) {
            Fixtures.Decision d =
                    new Fixtures.Decision(
                            "阿明",
                            Fixtures.Emotion.sad,
                            null,
                            null,
                            Fixtures.Pace.normal,
                            Fixtures.Volume.normal,
                            "說話低沉");
            predicted.record(
                    d,
                    new JSONObject()
                            .put("inference_ms", new int[] {80, 20, 60, 10}[i])
                            .put("valid_description", true)
                            .put("emotion", d.emotion.name()),
                    100 + i);
            assert predicted.report.has("predicted") == (i == 3);
        }
        assert predicted.report.getInt("valid_descriptions") == 4;
        assert predicted.report.getInt("max_case_end_pss_kib") == 103;
        assert predicted.report.getDouble("median_ms") == 40;
        assert !predicted.report.toString().contains("說話低沉");
        assert !predicted.report.toString().contains("阿明");
        Run trialRun = new Run(suite, false, "snapshot", "hash");
        PromptTrial trial = new PromptTrial();
        for (int i = 0; i < 24; i++) {
            JSONObject arms = new JSONObject();
            for (int k = 0; k < 4; k++) {
                int arm = PromptTrial.arm(i, k);
                arms.put(
                        "" + arm,
                        new JSONObject()
                                .put("emotion", arm == 7 ? "angry" : "neutral")
                                .put("inference_ms", i + arm));
            }
            assert arms.length() == 4;
            trial.record(trialRun, arms, 90);
            assert trialRun.report.has("comparison") == (i == 23);
        }
        JSONObject summary = trialRun.report.getJSONObject("comparison");
        assert summary.getJSONObject("0").getDouble("median_ms") == 11.5;
        assert summary.getJSONObject("7").getInt("false_interventions") == 5;
        assert !summary.getJSONObject("4").has("speaker_accuracy");
        Run cancelled = new Run(suite, false, "snapshot", "hash");
        cancelled.step();
        cancelled.report.put("status", "cancelled");
        assert Run.recover(cancelled.report.toString()).getString("status").equals("cancelled");
    }
}
