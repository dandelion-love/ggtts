package dev.ggtts.fold8;

import java.io.*;
import java.nio.charset.*;
import java.nio.file.*;

public class HybridTest {
    public static void main(String[] args) throws Exception {
        Fixtures f =
                Fixtures.parse(
                        new String(
                                Files.readAllBytes(Paths.get("assets/cantonese-hybrid-v1.json")),
                                StandardCharsets.UTF_8));
        assert Hybrid.cue(f.cases(false).get(4)) == null;
        assert Hybrid.cue(f.cases(false).get(11)) == null;
        Run smoke = new Run(f, true, "test", "test");
        Hybrid router = new Hybrid();
        for (int i = 0; i < 4; i++) router.step(smoke, null, false, () -> 1);
        assert smoke.report.getInt("skipped") == 4 && router.calls == 0;
        assert smoke.report.getJSONObject("predicted").getDouble("macro_f1") == 1;
        assert !smoke.report.getJSONObject("predicted").has("speaker_accuracy");
        assert !smoke.report.toString().contains("阿明");
        if (args.length == 0) return;
        ModelFile[] models =
                ModelFile.load(new FileInputStream("assets/models.json"), new File(args[0]));
        if (args.length == 2 && args[1].equals("cast")) {
            for (ModelFile file : models) {
                if (!file.name.startsWith("LFM3")) continue;
                try (FileInputStream in = new FileInputStream(file.target)) {
                    file.verify(in, null, n -> {});
                }
                Engine.signal(false);
                try (Engine engine = new Engine(file, 2)) {
                    for (int i = 0; i < Engine.CAST.length; i++) {
                        String profile = engine.profile(i);
                        assert profile.matches("..，音高..，共鳴..。");
                    }
                }
                System.out.println("Three bounded profiles passed");
                return;
            }
            throw new IllegalStateException("Missing LFM3 pin");
        }
        try (FileInputStream in = new FileInputStream(models[0].target)) {
            models[0].verify(in, null, n -> {});
        }
        Engine.signal(false);
        for (boolean baseline : new boolean[] {true, false}) {
            Run run = new Run(f, false, "host", "test");
            Hybrid h = new Hybrid();
            try (Engine engine = new Engine(models[0], 4)) {
                while (run.rows.length() < run.cases.size()) h.step(run, engine, baseline, () -> 0);
            }
            assert baseline ? h.calls == 24 : h.calls > 0 && h.calls < 24;
            assert !run.report.toString().contains("阿明");
            System.out.println(run.report);
        }
    }
}
