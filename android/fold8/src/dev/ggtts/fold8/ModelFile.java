package dev.ggtts.fold8;

import org.json.*;

import java.io.*;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.*;
import java.util.function.IntConsumer;

final class ModelFile {
    final String name, sha, repo, revision, owner;
    final long bytes;
    final File target;

    ModelFile(JSONObject config, File home) throws JSONException {
        name = config.getString("file");
        sha = config.getString("sha256");
        bytes = config.getLong("bytes");
        owner = config.optString("owner", "LiquidAI");
        repo = "https://huggingface.co/" + owner + "/" + config.getString("repo");
        revision = config.getString("revision");
        target = new File(home, name);
    }

    String url() {
        return repo + "/resolve/" + revision + "/" + name;
    }

    static ModelFile[] load(InputStream stream, File home) throws IOException, JSONException {
        try (BufferedReader in = new BufferedReader(new InputStreamReader(stream, "UTF-8"))) {
            StringBuilder text = new StringBuilder();
            for (String line; (line = in.readLine()) != null; ) text.append(line);
            JSONArray list = new JSONArray(text.toString());
            ModelFile[] out = new ModelFile[list.length()];
            for (int i = 0; i < out.length; i++)
                out[i] = new ModelFile(list.getJSONObject(i), home);
            return out;
        }
    }

    boolean hasSpace() {
        return target.getParentFile().getUsableSpace() >= bytes + 64L * 1024 * 1024;
    }

    void verify(InputStream source, OutputStream copy, IntConsumer progress) throws IOException {
        MessageDigest digest;
        try {
            digest = MessageDigest.getInstance("SHA-256");
        } catch (NoSuchAlgorithmException e) {
            throw new AssertionError(e);
        }
        byte[] block = new byte[128 * 1024];
        long count = 0;
        int last = -1;
        for (int n; (n = source.read(block)) != -1; ) {
            if (Thread.currentThread().isInterrupted()) throw new InterruptedIOException();
            count += n;
            if (count > bytes) throw new IOException("Unexpected length");
            digest.update(block, 0, n);
            if (copy != null) copy.write(block, 0, n);
            int pct = (int) (count * 100 / bytes);
            if (pct != last) progress.accept(last = pct);
        }
        StringBuilder hex = new StringBuilder();
        for (byte b : digest.digest()) hex.append(String.format("%02x", b & 255));
        if (count != bytes || !sha.contentEquals(hex))
            throw new IOException("Model verification failed");
    }

    void install(InputStream source, IntConsumer progress) throws IOException {
        File temp = new File(target.getPath() + ".part");
        try {
            try (FileOutputStream out = new FileOutputStream(temp)) {
                verify(source, out, progress);
                out.getFD().sync();
            }
            if (Thread.currentThread().isInterrupted()) throw new InterruptedIOException();
            Files.move(
                    temp.toPath(),
                    target.toPath(),
                    StandardCopyOption.ATOMIC_MOVE,
                    StandardCopyOption.REPLACE_EXISTING);
        } finally {
            temp.delete();
        }
    }
}
