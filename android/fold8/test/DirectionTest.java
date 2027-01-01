package dev.ggtts.fold8;

import org.json.*;

import java.io.*;
import java.nio.file.*;
import java.util.*;

public class DirectionTest {
    public static void main(String[] args) throws Exception {
        String data = new String(Files.readAllBytes(Paths.get("assets/direction-v1.tsv")), "UTF-8");
        Direction book = new Direction(data);
        try {
            new Direction(data.replace("D02", "D01"));
            throw new AssertionError();
        } catch (IllegalArgumentException expected) {
        }
        Run run = new Run(book, "test", "test");
        assert run.report.getInt("expected") == 24;
        List<String> replies = args.length == 1 ? Files.readAllLines(Paths.get(args[0])) : null;
        for (int i = 0; i < 24; i++) {
            String[] row = book.lines.get(i);
            JSONObject reply;
            if (replies == null) {
                JSONObject d = new JSONObject();
                for (int k = 0; k < Direction.AXES.length; k++)
                    d.put(
                            Direction.AXES[k],
                            k == 0
                                    ? row[3].replace("ming", "阿明")
                                            .replace("ching", "阿晴")
                                            .replace("tak", "阿德")
                                    : row[k + 3]);
                reply =
                        new JSONObject()
                                .put("decision", d)
                                .put("input_tokens", 100)
                                .put("forward_ms", 1);
            } else {
                String[] fields = replies.get(i).split("\\t");
                assert fields[0].equals(row[0]) && fields[1].equals("18");
                reply = new JSONObject(fields[2]);
            }
            book.record(run, reply.put("inference_ms", reply.getDouble("forward_ms")), 10);
            assert !run.report.toString().contains("阿");
            if (i != 23) assert !run.report.has("direction");
        }
        assert run.report.getString("status").equals("complete");
        if (replies == null) {
            for (String axis : Direction.AXES) {
                JSONObject result = run.report.getJSONObject("direction").getJSONObject(axis);
                assert result.getInt("model") == 24;
                assert result.getInt("model_pairs") == result.getInt("changed_pairs");
            }
        } else System.out.println(run.report);
        if (args.length == 2) {
            ModelFile f =
                    ModelFile.load(new FileInputStream("assets/models.json"), new File(args[1]))[0];
            try (FileInputStream in = new FileInputStream(f.target)) {
                f.verify(in, null, n -> {});
            }
            Engine.signal(false);
            try (Engine engine = new Engine(f, 4)) {
                Run live = new Run(book, "host", "test");
                for (String[] line : book.lines) {
                    book.record(live, engine.direct(line[1], line[2]), 0);
                    if (args[0].equals("smoke")) break;
                }
                System.out.println(live.report);
            }
        }
    }
}
