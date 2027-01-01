package dev.ggtts.fold8;

import org.json.*;

import java.io.*;
import java.nio.file.*;
import java.util.*;

/** Optional real-weight integration smoke test. Args: model directory and catalogue index. */
public final class InferenceTest {
    public static void main(String[] args) throws Exception {
        Fixtures suite =
                Fixtures.parse(
                        new String(
                                Files.readAllBytes(Paths.get("assets/cantonese-v1.json")),
                                "UTF-8"));
        ModelFile f =
                ModelFile.load(new FileInputStream("assets/models.json"), new File(args[0]))[
                        Integer.parseInt(args[1])];
        try (InputStream in = new FileInputStream(f.target)) {
            f.verify(in, null, n -> {});
        }
        Map<String, Fixtures.Decision> results = new LinkedHashMap<>();
        Engine.signal(false);
        try (Engine e = new Engine(f, 2)) {
            for (Fixtures.Case c : suite.cases(true)) {
                JSONObject row = new JSONObject();
                Fixtures.Decision d = e.infer(c, row);
                assert row.getInt("input_tokens") > 0;
                assert !row.has("text") && !row.has("description");
                System.out.println(c.id + " " + row + " " + d.toJson());
                results.put(c.id, d);
                if (Boolean.getBoolean("fold.oneCase")) break;
            }
            Engine.signal(true);
            try {
                e.infer(suite.cases(true).get(0), new JSONObject());
                throw new AssertionError("cancel");
            } catch (IllegalStateException expected) {
            }
        }
        System.out.println(suite.score(results));
    }
}
