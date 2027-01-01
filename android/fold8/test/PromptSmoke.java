package dev.ggtts.fold8;

import java.io.File;
import java.io.FileInputStream;
import java.nio.file.Files;
import java.nio.file.Paths;
import org.json.JSONObject;

/** Verify the JNI dispatch for the four arms and the unchanged five-question mode. */
public final class PromptSmoke {
    public static void main(String[] args) throws Exception {
        Fixtures suite = Fixtures.parse(new String(
            Files.readAllBytes(Paths.get("assets/cantonese-v1.json")), "UTF-8"));
        ModelFile f = ModelFile.load(new FileInputStream("assets/models.json"), new File(args[0]))[0];
        try (FileInputStream in = new FileInputStream(f.target)) {
            f.verify(in, null, n -> {});
        }
        Fixtures.Case c = suite.tuningCases().get(3);
        Engine.signal(false);
        try (Engine e = new Engine(f, 4)) {
            for (int arm : PromptTrial.ARMS) {
                JSONObject row = new JSONObject();
                Fixtures.Decision d = e.infer(c, row, arm);
                assert d.speaker == null && d.pace == null && d.volume == null;
                assert row.getInt("input_tokens") > 0;
                System.out.println(arm + " " + row);
            }
            Fixtures.Decision full = e.infer(c, new JSONObject());
            assert full.pace != null && full.volume != null;
        }
    }
}
