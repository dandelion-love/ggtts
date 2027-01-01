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
        Run cancelled = new Run(suite, false, "snapshot", "hash");
        cancelled.step();
        cancelled.report.put("status", "cancelled");
        assert Run.recover(cancelled.report.toString()).getString("status").equals("cancelled");
    }
}
