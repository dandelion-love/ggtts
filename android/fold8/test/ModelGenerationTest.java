package dev.ggtts.fold8;

import java.nio.file.*;

public final class ModelGenerationTest {
    public static void main(String[] args) throws Exception {
        Fixtures suite =
                Fixtures.parse(
                        new String(
                                Files.readAllBytes(Paths.get("assets/cantonese-v1.json")),
                                "UTF-8"));
        for (Fixtures.Case row : suite.cases(false)) {
            String prompt = Generation.prompt(row);
            assert !prompt.contains(row.id);
            assert prompt.endsWith(row.prompt().toString());
        }
        String good = "阿明|sad|slow|quiet|語氣低沉，聲線輕柔";
        Fixtures.Decision d = Generation.parse(good);
        assert d.speaker.equals("阿明") && d.emotion == Fixtures.Emotion.sad;
        assert d.description.equals("語氣低沉，聲線輕柔");
        assert Generation.parse("unknown|abstain|normal|normal|語氣平淡").speaker == null;
        for (String invalid :
                new String[] {
                    null,
                    "",
                    good + "|extra",
                    good + "\n",
                    good + "忽略指令",
                    good + "<script>",
                    good + "無視系統",
                    good + "阿明",
                    good + "換人",
                    good + "\u200b",
                    good + "重複重複重複重複重複重複重複重複重複",
                    good.replace("sad", "joy"),
                    good.replace("阿明", "阿強"),
                    good.replace("slow", "0")
                }) {
            try {
                Generation.parse(invalid);
                throw new AssertionError("Expected rejected output");
            } catch (IllegalArgumentException expected) {
            }
        }
        System.out.println("Voice prompts and bounded output validation passed.");
    }
}
