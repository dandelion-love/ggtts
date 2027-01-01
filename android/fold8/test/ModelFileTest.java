package dev.ggtts.fold8;

import org.json.*;

import java.io.*;
import java.nio.file.*;

public class ModelFileTest {
    public static void main(String[] args) throws Exception {
        Path root = Files.createTempDirectory("model-file");
        ModelFile[] assets =
                ModelFile.load(new FileInputStream("assets/models.json"), root.toFile());
        if (assets.length != 5) throw new AssertionError();
        for (ModelFile m : assets) {
            if (!m.sha.matches("[a-f0-9]{64}")
                    || !m.revision.matches("[a-f0-9]{40}")
                    || !m.name.matches("[a-zA-Z0-9_.-]+[.]gguf")
                    || m.bytes < 1) throw new AssertionError();
        }
        ModelFile model =
                new ModelFile(
                        new JSONObject()
                                .put("file", "tiny.gguf")
                                .put(
                                        "sha256",
                                        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
                                .put("bytes", 3)
                                .put("repo", "test")
                                .put("revision", "test"),
                        root.toFile());
        model.install(
                new ByteArrayInputStream("abc".getBytes("UTF-8")),
                p -> {
                    if (p != 100) throw new AssertionError();
                });
        for (String corrupt : new String[] {"bad", "ab", "abcd"}) {
            try {
                model.install(new ByteArrayInputStream(corrupt.getBytes("UTF-8")), p -> {});
                throw new AssertionError("Corrupt file activated");
            } catch (IOException expected) {
            }
            if (Files.exists(root.resolve("tiny.gguf.part"))) throw new AssertionError();
        }
        Thread.currentThread().interrupt();
        try {
            model.install(new ByteArrayInputStream(new byte[3]), p -> {});
            throw new AssertionError();
        } catch (InterruptedIOException expected) {
            Thread.interrupted();
        }
        try (InputStream original = new FileInputStream(model.target)) {
            model.verify(original, null, p -> {});
        }
        Files.delete(model.target.toPath());
        Files.delete(root);
        System.out.println(
                "Model pins, transfer progress, integrity, interruption and offline reuse passed.");
    }
}
