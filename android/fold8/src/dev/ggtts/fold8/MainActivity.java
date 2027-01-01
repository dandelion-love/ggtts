package dev.ggtts.fold8;

import android.app.*;
import android.content.*;
import android.graphics.*;
import android.graphics.drawable.GradientDrawable;
import android.os.*;
import android.view.*;
import android.widget.*;

import org.json.*;

import java.io.*;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.*;

public final class MainActivity extends Activity {
    private static final int INK = 0xff123c37,
            GREEN = 0xff006956,
            MUTE = 0xff48665e,
            WHITE = Color.WHITE;
    private static final String CURRENT = "current", EXPORT = "export";
    private static volatile boolean running, stop;
    private static volatile String error, stage;
    private static volatile boolean engineActive;
    private static final String DETAILS = "local_voice_notes";
    private static final int THREADS = 4;
    private long frame;
    private static volatile long change;

    private static void phase(String label) {
        stage = label;
        change++;
    }

    private void tick() {
        if (!running || frame != change) render();
        else handler.postDelayed(refresh, 300);
    }

    private SharedPreferences prefs;
    private LinearLayout page;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable refresh = this::tick;
    private String revision;
    private Fixtures suite, fresh;
    private Direction book;
    private String bookHash;
    private String freshHash;
    private String hash;

    private byte[] asset(String name) throws IOException {
        try (InputStream in = getAssets().open(name);
                ByteArrayOutputStream out = new ByteArrayOutputStream()) {
            byte[] buf = new byte[4096];
            for (int n; (n = in.read(buf)) != -1; ) out.write(buf, 0, n);
            return out.toByteArray();
        }
    }

    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        prefs = getSharedPreferences("controls", MODE_PRIVATE);
        ScrollView scroll = new ScrollView(this);
        scroll.setOnApplyWindowInsetsListener(
                (v, w) -> {
                    v.setPadding(
                            w.getSystemWindowInsets().left,
                            w.getSystemWindowInsets().top,
                            w.getSystemWindowInsets().right,
                            w.getSystemWindowInsets().bottom);
                    return w;
                });
        page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setPadding(dp(20), dp(24), dp(20), dp(32));
        int width = Math.min(getResources().getDisplayMetrics().widthPixels, dp(680));
        scroll.addView(page, new FrameLayout.LayoutParams(width, -2, Gravity.CENTER_HORIZONTAL));
        setContentView(scroll);
        try {
            revision = new String(asset("revision"), StandardCharsets.UTF_8).trim();
            byte[] raw = asset("cantonese-v1.json");
            StringBuilder h = new StringBuilder();
            for (byte b : MessageDigest.getInstance("SHA-256").digest(raw))
                h.append(String.format(Locale.US, "%02x", b));
            hash = h.toString();
            suite = Fixtures.parse(new String(raw, StandardCharsets.UTF_8));
            raw = asset("cantonese-hybrid-v1.json");
            fresh = Fixtures.parse(new String(raw, StandardCharsets.UTF_8));
            h.setLength(0);
            for (byte b : MessageDigest.getInstance("SHA-256").digest(raw))
                h.append(String.format(Locale.US, "%02x", b));
            freshHash = h.toString();
            raw = asset("direction-v1.tsv");
            book = new Direction(new String(raw, StandardCharsets.UTF_8));
            h.setLength(0);
            for (byte b : MessageDigest.getInstance("SHA-256").digest(raw))
                h.append(String.format(Locale.US, "%02x", b));
            bookHash = h.toString();
            if (!running && prefs.contains(CURRENT)) {
                prefs.edit()
                        .putString(CURRENT, Run.recover(prefs.getString(CURRENT, "")).toString())
                        .apply();
            }
        } catch (Exception e) {
            error = "Could not open local data. Check this installation.";
        }
    }

    @Override
    public void onResume() {
        super.onResume();
        render();
    }

    @Override
    public void onPause() {
        handler.removeCallbacks(refresh);
        super.onPause();
    }

    private int dp(int x) {
        return Math.round(x * getResources().getDisplayMetrics().density);
    }

    private GradientDrawable fill(int color) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(color);
        shape.setCornerRadius(dp(18));
        return shape;
    }

    private TextView line(LinearLayout box, String value, int size, int color, boolean bold) {
        TextView t = new TextView(this);
        t.setText(value);
        t.setTextSize(size);
        t.setTextColor(color);
        if (bold) t.setTypeface(Typeface.DEFAULT_BOLD);
        t.setPadding(0, dp(3), 0, dp(5));
        box.addView(t);
        return t;
    }

    private LinearLayout card(int color) {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setBackground(fill(color));
        box.setPadding(dp(18), dp(16), dp(18), dp(16));
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(-1, -2);
        p.topMargin = dp(14);
        page.addView(box, p);
        return box;
    }

    private void action(LinearLayout box, String label, boolean primary, Runnable click) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextColor(primary ? WHITE : INK);
        b.setBackground(fill(primary ? GREEN : 0xffdcefe7));
        b.setOnClickListener(v -> click.run());
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(-1, -2);
        p.topMargin = dp(10);
        box.addView(b, p);
    }

    private String pct(JSONObject o, String k) {
        return o.isNull(k) ? "—" : String.format(Locale.US, "%.1f%%", 100 * o.optDouble(k));
    }

    private void render() {
        if (running) getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        frame = change;
        handler.removeCallbacks(refresh);
        page.removeAllViews();
        line(page, "GGTTS    /    FOLD LAB     •     0.5.0", 13, GREEN, true);
        line(page, "Cantonese delivery", 29, INK, true);
        line(
                page,
                "Compare on-device text predictions with two controls. Voice descriptions are shown"
                        + " locally. No audio is synthesized.",
                15,
                MUTE,
                false);
        if (error != null) line(page, error, 15, 0xff9f351d, true);
        if (suite == null || fresh == null) return;
        boolean busy = running;
        String current = prefs.getString(CURRENT, null);
        if (current != null)
            try {
                JSONObject j = new JSONObject(current);
                JSONArray rows = j.getJSONArray("rows");
                LinearLayout result = card(INK);
                line(
                        result,
                        j.getString("mode").toUpperCase(Locale.US)
                                + "   /   "
                                + j.getString("status").toUpperCase(Locale.US),
                        13,
                        0xffa3f2c9,
                        true);
                line(
                        result,
                        rows.length() + " of " + j.getInt("expected") + " cases",
                        23,
                        WHITE,
                        true);
                if (j.has("stage"))
                    line(result, "Last stage   ·   " + j.optString("stage"), 14, WHITE, false);
                if (j.has("model")) {
                    line(result, j.getString("model"), 14, WHITE, false);
                    if (j.has("direction")) {
                        line(result, "Correct / 24     ·     d1 vs rules", 15, WHITE, true);
                        for (String axis : Direction.AXES) {
                            JSONObject counts = j.getJSONObject("direction").getJSONObject(axis);
                            line(
                                    result,
                                    axis
                                            + "    "
                                            + counts.getInt("model")
                                            + " vs "
                                            + counts.getInt("rules")
                                            + (counts.getInt("changed_pairs") == 0
                                                    ? ""
                                                    : "\nBoth right out of "
                                                            + counts.getInt("changed_pairs")
                                                            + " pairs    "
                                                            + counts.getInt("model_pairs")
                                                            + " vs "
                                                            + counts.getInt("rules_pairs")),
                                    15,
                                    WHITE,
                                    false);
                        }
                    }
                    if (j.has("comparison")) {
                        line(result, "Emotion macro F1   ·   median time", 15, WHITE, true);
                        for (int idx = 0; idx < PromptTrial.ARMS.length; idx++) {
                            JSONObject o =
                                    j.getJSONObject("comparison")
                                            .getJSONObject("" + PromptTrial.ARMS[idx]);
                            line(
                                    result,
                                    PromptTrial.LABELS[idx]
                                            + "   "
                                            + pct(o, "macro_f1")
                                            + "   ·   "
                                            + Math.round(o.getDouble("median_ms"))
                                            + " ms",
                                    15,
                                    WHITE,
                                    false);
                        }
                    }
                    if (j.has("predicted")) {
                        line(
                                result,
                                "Emotion macro F1   "
                                        + pct(j.getJSONObject("predicted"), "macro_f1"),
                                20,
                                WHITE,
                                true);
                        line(
                                result,
                                String.format(
                                        Locale.US,
                                        "%.0f ms median per case   ·   %.1f s load",
                                        j.getDouble("median_ms"),
                                        j.getDouble("load_ms") / 1000),
                                14,
                                WHITE,
                                false);
                        if (j.has("routing"))
                            line(
                                    result,
                                    j.getString("routing")
                                            + " · "
                                            + j.getInt("model_calls")
                                            + " model calls · tags only F1 "
                                            + pct(j.getJSONObject("tag_control"), "macro_f1"),
                                    14,
                                    WHITE,
                                    false);
                        else
                            line(
                                    result,
                                    "Model · speaker accuracy   "
                                            + pct(j.getJSONObject("predicted"), "speaker_accuracy"),
                                    14,
                                    WHITE,
                                    false);
                        line(
                                result,
                                "False interventions   "
                                        + pct(
                                                j.getJSONObject("predicted"),
                                                "false_intervention_rate"),
                                14,
                                WHITE,
                                false);
                        if (j.has("valid_descriptions"))
                            line(
                                    result,
                                    "Valid descriptions   "
                                            + j.getInt("valid_descriptions")
                                            + " / "
                                            + rows.length(),
                                    14,
                                    WHITE,
                                    false);
                    }
                }
                if (j.has("rule")) {
                    JSONObject r = j.getJSONObject("rule");
                    line(
                            result,
                            "Macro F1   ·   Rules "
                                    + pct(r, "macro_f1")
                                    + "    Neutral "
                                    + pct(j.getJSONObject("neutral"), "macro_f1"),
                            16,
                            WHITE,
                            true);
                    line(
                            result,
                            "Rules · false interventions   " + pct(r, "false_intervention_rate"),
                            14,
                            WHITE,
                            false);
                    line(
                            result,
                            "Rules · speaker accuracy   " + pct(r, "speaker_accuracy"),
                            14,
                            WHITE,
                            false);
                }
                if (!busy) {
                    action(result, "Inspect case results", false, () -> inspect(j));
                    action(
                            result,
                            "Review & save JSON",
                            false,
                            () -> {
                                new AlertDialog.Builder(this)
                                        .setTitle("Local report")
                                        .setMessage(
                                                "Includes the Android API level, run ID, build,"
                                                    + " fixture hash, model, timing, memory, case"
                                                    + " IDs, predictions and scores. Nothing is"
                                                    + " uploaded.\n\n"
                                                        + current)
                                        .setPositiveButton(
                                                "Save JSON", (dialog, button) -> save(current))
                                        .setNegativeButton("Close", null)
                                        .show();
                            });
                }
            } catch (JSONException e) {
                line(page, "Incomplete report. Start another run.", 15, MUTE, false);
            }
        if (busy) {
            line(page, stage == null ? "Preparing…" : stage, 16, GREEN, true);
            if (!stop)
                action(
                        page,
                        "Cancel run",
                        false,
                        () -> {
                            stop = true;
                            if (engineActive) Engine.signal(true);
                            phase("Stopping after current operation…");
                        });
            handler.postDelayed(refresh, 300);
            return;
        }
        LinearLayout files = card(WHITE);
        ActivityManager.MemoryInfo m = memory();
        line(files, "On-device models", 19, INK, true);
        line(
                files,
                String.format(
                        Locale.US,
                        "%.1f GB free storage   ·   %.1f GB available RAM",
                        getFilesDir().getUsableSpace() / 1e9,
                        m.availMem / 1e9),
                14,
                MUTE,
                false);
        line(
                files,
                "Download or import one GGUF first. Start with d1-600M. Save your report before"
                        + " starting another run.",
                14,
                MUTE,
                false);
        action(files, "Get or manage models", false, () -> ModelPanel.open(this));
        action(files, "Audiobook direction · 12 pairs", true, () -> comparePrompts(false, true));
        action(files, "Fresh 24 · hybrid or d1", true, () -> comparePrompts(true));
        action(files, "Prepare character voices", false, () -> choose(true));
        if (prefs.contains("cast")) line(files, prefs.getString("cast", ""), 14, INK, false);
        action(files, "Compare prompts · d1-600M", true, () -> comparePrompts(false));
        action(files, "Run a model", false, () -> choose(false));
        LinearLayout controls = card(WHITE);
        line(controls, "Controls only", 18, INK, true);
        line(controls, "Check the rules and neutral baseline without a download.", 14, MUTE, false);
        action(controls, "Quick check  ·  4 cases", false, () -> start(true, null));
        action(controls, "Full controls  ·  24 cases", false, () -> start(false, null));
        line(
                page,
                "Local test build   ·   " + revision.substring(0, Math.min(10, revision.length())),
                12,
                MUTE,
                false);
    }

    private ActivityManager.MemoryInfo memory() {
        ActivityManager.MemoryInfo m = new ActivityManager.MemoryInfo();
        getSystemService(ActivityManager.class).getMemoryInfo(m);
        return m;
    }

    private void comparePrompts(boolean hybrid) {
        comparePrompts(hybrid, false);
    }

    private void comparePrompts(boolean hybrid, boolean audiobook) {
        if (ModelService.active != null) {
            toast("Wait for the transfer to finish.");
            return;
        }
        try {
            ModelFile f = ModelFile.load(getAssets().open("models.json"), getFilesDir())[0];
            if (!f.name.startsWith("d1-omni-600M")) throw new IOException();
            if (!f.target.exists()) {
                toast("Install d1-omni-600M first");
                ModelPanel.open(this);
                return;
            }
            ActivityManager.MemoryInfo m = memory();
            if (audiobook) {
                if (book == null) {
                    toast("Missing direction cases");
                    return;
                }
                new AlertDialog.Builder(this)
                        .setTitle("Audiobook direction")
                        .setMessage(
                                "24 lines · d1-600M and rules. Predict speaker, pace, volume, pause"
                                    + " and intent. No audio. Save your previous report first.")
                        .setPositiveButton(
                                "Start", (d, w) -> start(false, f, false, false, false, true))
                        .setNegativeButton("Cancel", null)
                        .show();
                return;
            }
            new AlertDialog.Builder(this)
                    .setTitle(hybrid ? "Fresh 24 · emotion only" : "Compare four prompts")
                    .setMessage(
                            (m.lowMemory || m.availMem < f.bytes + 768L * 1024 * 1024
                                            ? "Low memory. Close other apps before starting.\n\n"
                                            : "")
                                    + (hybrid
                                            ? "Save each report before the next run. Compare"
                                                  + " explicit speech tags with d1 fallback against"
                                                  + " d1 on every line. Both include a tags-only"
                                                  + " control."
                                            : "Only emotion is measured. Each case runs the"
                                                  + " original question, a focused question, four"
                                                  + " examples and a rule-assisted cue translation."
                                                  + " Save the previous report before continuing."))
                    .setPositiveButton(
                            hybrid ? "Hybrid" : "24 cases",
                            (d, w) -> start(false, f, !hybrid, hybrid, false))
                    .setNegativeButton(
                            hybrid ? "d1 only" : "4 cases",
                            (d, w) -> start(!hybrid, f, !hybrid, hybrid, true))
                    .setNeutralButton("Cancel", null)
                    .show();
        } catch (IOException | JSONException e) {
            toast("Cannot open the model catalogue.");
        }
    }

    private void choose(boolean cast) {
        if (ModelService.active != null) {
            toast("Wait for the transfer or cancel it in Manage models.");
            return;
        }
        try {
            List<ModelFile> files = new ArrayList<>();
            for (ModelFile f : ModelFile.load(getAssets().open("models.json"), getFilesDir()))
                if (f.target.isFile() && (!cast || !f.name.startsWith("d1-"))) files.add(f);
            if (files.isEmpty()) {
                if (cast) toast("Install LFM3 or MiniCPM5 for character preparation");
                ModelPanel.open(this);
                return;
            }
            String[] names = new String[files.size()];
            for (int i = 0; i < names.length; i++) names[i] = files.get(i).name;
            new AlertDialog.Builder(this)
                    .setTitle("Choose installed model")
                    .setItems(
                            names,
                            (d, i) -> {
                                ModelFile f = files.get(i);
                                ActivityManager.MemoryInfo m = memory();
                                if (cast) {
                                    new AlertDialog.Builder(this)
                                            .setTitle("Prepare three fictional characters")
                                            .setMessage(
                                                    "Uses "
                                                            + f.name
                                                            + " locally. Reuse cached descriptions"
                                                            + " when available. No audio will be"
                                                            + " created.")
                                            .setPositiveButton("Prepare", (x, y) -> prepare(f))
                                            .setNegativeButton("Cancel", null)
                                            .show();
                                    return;
                                }
                                boolean low =
                                        m.lowMemory || m.availMem < f.bytes + 768L * 1024 * 1024;
                                new AlertDialog.Builder(this)
                                        .setTitle(f.name)
                                        .setMessage(
                                                (low
                                                                ? "Low memory. Close other apps"
                                                                        + " before running. Android"
                                                                        + " may stop the run.\n\n"
                                                                : "")
                                                        + "CPU · 4 threads. Keep Fold Lab open."
                                                        + " Each run verifies the file and replaces"
                                                        + " the previous report. The first case may"
                                                        + " take longer.")
                                        .setNeutralButton("Back", null)
                                        .setPositiveButton("4 cases", (x, y) -> start(true, f))
                                        .setNegativeButton("24 cases", (x, y) -> start(false, f))
                                        .show();
                            })
                    .show();
        } catch (Exception e) {
            toast("Cannot load model list");
        }
    }

    private void prepare(ModelFile file) {
        if (running || ModelService.active != null) return;
        running = true;
        stop = false;
        error = null;
        phase("Checking character cache…");
        new Thread(
                        () -> {
                            long start = System.nanoTime();
                            try {
                                StringBuilder summary = new StringBuilder(file.name);
                                try (LazyEngine holder = new LazyEngine()) {
                                    for (int i = 0; i < Engine.CAST.length; i++) {
                                        if (stop) return;
                                        String key =
                                                "cast1/"
                                                        + revision
                                                        + "/"
                                                        + file.sha
                                                        + "/"
                                                        + Engine.profilePrompt(i);
                                        String text = prefs.getString(key, null);
                                        boolean hit = text != null;
                                        if (!hit) {
                                            if (holder.engine == null) {
                                                phase("Checking model…");
                                                try (InputStream in =
                                                        new FileInputStream(file.target)) {
                                                    file.verify(
                                                            in,
                                                            null,
                                                            n -> {
                                                                if (stop)
                                                                    throw new java.util.concurrent
                                                                            .CancellationException();
                                                            });
                                                }
                                                if (stop) return;
                                                Engine.signal(false);
                                                engineActive = true;
                                                holder.engine = new Engine(file, THREADS);
                                            }
                                            phase("Preparing " + Engine.CAST[i]);
                                            if (stop) return;
                                            text = holder.engine.profile(i);
                                            if (stop) return;
                                            if (!prefs.edit().putString(key, text).commit())
                                                throw new IOException();
                                        }
                                        summary.append("\n")
                                                .append(Engine.CAST[i])
                                                .append(hit ? " · cached · " : " · new · ")
                                                .append(text);
                                    }
                                }
                                summary.append("\n")
                                        .append((System.nanoTime() - start) / 1000000)
                                        .append(" ms total");
                                if (!stop)
                                    prefs.edit().putString("cast", summary.toString()).apply();
                            } catch (Exception | LinkageError e) {
                                if (!stop)
                                    error =
                                            "Character preparation failed. Check the model and"
                                                    + " retry.";
                            } finally {
                                engineActive = false;
                                running = false;
                                change++;
                            }
                        },
                        "prepare-cast")
                .start();
        render();
    }

    private static class LazyEngine implements AutoCloseable {
        Engine engine;

        public void close() {
            if (engine != null) engine.close();
        }
    }

    private void saveRun(Run run, JSONObject details) throws IOException {
        if (!prefs.edit()
                .putString(CURRENT, run.report.toString())
                .putString(DETAILS, details.toString())
                .commit()) throw new IOException();
        change++;
    }

    private void start(boolean smoke, ModelFile file) {
        start(smoke, file, false, false, false);
    }

    private void start(
            boolean smoke, ModelFile file, boolean compare, boolean hybrid, boolean baseline) {
        start(smoke, file, compare, hybrid, baseline, false);
    }

    private void start(
            boolean smoke,
            ModelFile file,
            boolean compare,
            boolean hybrid,
            boolean baseline,
            boolean audiobook) {
        Hybrid routing = new Hybrid();
        PromptTrial trial = compare ? new PromptTrial() : null;
        if (running) return;
        running = true;
        stop = false;
        error = null;
        phase("Preparing…");
        if (page.getParent() instanceof ScrollView) ((ScrollView) page.getParent()).scrollTo(0, 0);
        new Thread(
                        () -> {
                            Run run = null;
                            JSONObject details = new JSONObject();
                            String failure = "prepare";
                            try {
                                run =
                                        audiobook
                                                ? new Run(book, revision, bookHash)
                                                : new Run(
                                                        hybrid ? fresh : suite,
                                                        smoke,
                                                        revision,
                                                        hybrid ? freshHash : hash);
                                JSONObject j = run.report;
                                j.put("app_version", "0.5.0")
                                        .put("android_api", Build.VERSION.SDK_INT);
                                if (file != null) {
                                    j.put("schema", "ggtts-fold-inference/1")
                                            .put("model", file.name)
                                            .put("sha256", file.sha)
                                            .put("weight_bytes", file.bytes)
                                            .put("revision", file.revision)
                                            .put(
                                                    "runtime",
                                                    new String(
                                                                    asset("runtime"),
                                                                    StandardCharsets.UTF_8)
                                                            .trim())
                                            .put("threads", THREADS)
                                            .put("backend", "cpu")
                                            .put("abi", Build.SUPPORTED_ABIS[0])
                                            .put("device", Build.MODEL)
                                            .put(
                                                    "prompt",
                                                    file.name.startsWith("d1-")
                                                            ? "d1-choice-1"
                                                            : Generation.VERSION);
                                    if (audiobook)
                                        j.put("schema", Direction.SCHEMA)
                                                .put("prompt", "direction-1");
                                    if (hybrid)
                                        j.put("schema", "ggtts-fold-hybrid/1")
                                                .put("prompt", "d1-emotion-0")
                                                .put(
                                                        "routing",
                                                        baseline
                                                                ? "model-only"
                                                                : "explicit-tags-v1");
                                    if (compare)
                                        j.put("schema", "ggtts-fold-prompts/1")
                                                .put("prompt", "d1-emotion-ab-1")
                                                .put(
                                                        "arms",
                                                        new JSONObject()
                                                                .put("0", "original")
                                                                .put("4", "focused")
                                                                .put("5", "four_examples")
                                                                .put("7", "cue_translation"));
                                    saveRun(run, details);
                                    phase("Checking model checksum…");
                                    failure = "verify";
                                    long start = System.nanoTime();
                                    try (InputStream in = new FileInputStream(file.target)) {
                                        file.verify(
                                                in,
                                                null,
                                                n -> {
                                                    if (stop)
                                                        throw new java.util.concurrent
                                                                .CancellationException();
                                                    phase("Checking model   " + n + "%");
                                                });
                                    }
                                    j.put("verify_ms", (System.nanoTime() - start) / 1e6);
                                    if (stop)
                                        throw new java.util.concurrent.CancellationException();
                                    failure = "load";
                                    phase("Loading model…");
                                    Engine.signal(false);
                                    engineActive = true;
                                }
                                long start = System.nanoTime();
                                try (Engine e = file == null ? null : new Engine(file, THREADS)) {
                                    if (e != null) {
                                        j.put("load_ms", (System.nanoTime() - start) / 1e6);
                                        if (!e.decision)
                                            j.put("max_tokens", Generation.MAX_TOKENS)
                                                    .put("thinking", false)
                                                    .put("sampling", "greedy");
                                    }
                                    if (e != null) saveRun(run, details);
                                    failure = "predict";
                                    while (!stop && run.rows.length() < j.getInt("expected")) {
                                        int index = run.rows.length();
                                        phase(
                                                "Running case "
                                                        + (index + 1)
                                                        + " of "
                                                        + j.getInt("expected"));
                                        if (e != null) {
                                            if (audiobook) {
                                                String[] pair = book.lines.get(index);
                                                JSONObject reply = e.direct(pair[1], pair[2]);
                                                if (stop) break;
                                                book.record(run, reply, Debug.getPss());
                                                saveRun(run, details);
                                                continue;
                                            }
                                            Fixtures.Case c = run.cases.get(index);
                                            JSONObject m = new JSONObject();
                                            if (hybrid) {
                                                routing.step(run, e, baseline, Debug::getPss);
                                                saveRun(run, details);
                                                continue;
                                            }
                                            if (compare) {
                                                for (int k = 0;
                                                        k < PromptTrial.ARMS.length && !stop;
                                                        k++) {
                                                    int arm = PromptTrial.arm(index, k);
                                                    phase(
                                                            "Case "
                                                                    + (index + 1)
                                                                    + " · prompt "
                                                                    + (k + 1)
                                                                    + " of 4");
                                                    JSONObject measurement = new JSONObject();
                                                    e.infer(c, measurement, arm);
                                                    m.put("" + arm, measurement);
                                                }
                                                if (stop) break;
                                                trial.record(run, m, Debug.getPss());
                                                saveRun(run, details);
                                                continue;
                                            }
                                            Fixtures.Decision d = e.infer(c, m);
                                            if (stop) break;
                                            details.put(c.id, d.toJson());
                                            run.record(d, m, Debug.getPss());
                                        } else run.step();
                                        saveRun(run, details);
                                    }
                                }
                                if (stop && !"complete".equals(j.optString("status")))
                                    j.put("status", "cancelled");
                                saveRun(run, details);
                            } catch (Exception | LinkageError ex) {
                                if (!stop)
                                    error =
                                            "Run failed during "
                                                    + failure
                                                    + ". "
                                                    + ("verify".equals(failure)
                                                            ? "Remove the file and download again."
                                                            : "Check free memory and retry. Save"
                                                                    + " the report to diagnose.");
                                if (run != null)
                                    try {
                                        run.report
                                                .put("status", stop ? "cancelled" : "failed")
                                                .put("stage", failure);
                                        saveRun(run, details);
                                    } catch (Exception ignored) {
                                        error = "Unable to save report. Check storage.";
                                    }
                            } finally {
                                engineActive = false;
                                running = false;
                                change++;
                            }
                        },
                        "fold-inference")
                .start();
        render();
    }

    private void inspect(JSONObject j) {
        try {
            JSONArray rows = j.getJSONArray("rows");
            StringBuilder s = new StringBuilder();
            JSONObject details = new JSONObject(prefs.getString(DETAILS, "{}"));
            List<Fixtures.Case> cases =
                    (j.has("routing") ? fresh : suite).cases("smoke".equals(j.getString("mode")));
            for (int i = 0; i < rows.length(); i++) {
                JSONObject r = rows.getJSONObject(i);
                if (Direction.SCHEMA.equals(j.optString("schema"))) {
                    String[] f = book.lines.get(i);
                    s.append(f[0])
                            .append("  ")
                            .append(f[1])
                            .append(f[2])
                            .append("\nd1 / rules / reference\n");
                    for (int k = 0; k < Direction.AXES.length; k++) {
                        String axis = Direction.AXES[k];
                        s.append(axis)
                                .append("   ")
                                .append(r.getJSONObject("model").getString(axis))
                                .append(" / ")
                                .append(r.getJSONObject("rules").getString(axis))
                                .append(" / ")
                                .append(f[k + 3])
                                .append("\n");
                    }
                    s.append("\n");
                    continue;
                }
                s.append(r.optString("route", ""))
                        .append(" ")
                        .append(r.getString("id"))
                        .append("   ·   ")
                        .append(
                                r.has("arms")
                                        ? "Rules · " + r.getString("rule")
                                        : r.optString("emotion", r.getString("rule")))
                        .append("\n");
                if (i < cases.size() && cases.get(i).id.equals(r.getString("id")))
                    s.append(cases.get(i).context).append("\n").append(cases.get(i).target);
                if (r.has("arms")) {
                    for (int k = 0; k < PromptTrial.ARMS.length; k++) {
                        JSONObject m =
                                r.getJSONObject("arms").getJSONObject("" + PromptTrial.ARMS[k]);
                        s.append("\n")
                                .append(PromptTrial.LABELS[k])
                                .append(" · ")
                                .append(m.getString("emotion"));
                    }
                }
                JSONObject d = details.optJSONObject(r.getString("id"));
                if (d != null) {
                    s.append("\n")
                            .append(d.optString("speaker", "unknown"))
                            .append(" · ")
                            .append(d.optString("pace", "—"))
                            .append(" · ")
                            .append(d.optString("volume", "—"));
                    if (d.has("description")) s.append("\n").append(d.getString("description"));
                    s.append("\n").append(Math.round(r.optDouble("inference_ms"))).append(" ms");
                }
                s.append("\n\n");
            }
            new AlertDialog.Builder(this)
                    .setTitle(j.has("model") ? "Model predictions" : "Rule predictions")
                    .setMessage(s.toString())
                    .setPositiveButton("Close", null)
                    .show();
        } catch (JSONException e) {
            toast("Cannot display this report");
        }
    }

    private void toast(String msg) {
        Toast.makeText(this, msg, Toast.LENGTH_LONG).show();
    }

    private void save(String value) {
        prefs.edit().putString(EXPORT, value).apply();
        Intent picker =
                new Intent(Intent.ACTION_CREATE_DOCUMENT)
                        .setType("application/json")
                        .addCategory(Intent.CATEGORY_OPENABLE)
                        .putExtra(
                                Intent.EXTRA_TITLE, "fold-" + System.currentTimeMillis() + ".json");
        try {
            startActivityForResult(picker, 1);
        } catch (ActivityNotFoundException e) {
            toast("No document picker available");
        }
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        super.onActivityResult(code, result, data);
        if (code == ModelPanel.IMPORT
                && result == RESULT_OK
                && data != null
                && data.getData() != null) ModelPanel.importFile(this, data.getData());
        if (code != 1) return;
        String pending = prefs.getString(EXPORT, null);
        prefs.edit().remove(EXPORT).apply();
        if (result != RESULT_OK || data == null || data.getData() == null || pending == null)
            return;
        try (OutputStream out = getContentResolver().openOutputStream(data.getData(), "wt")) {
            if (out == null) throw new IOException();
            out.write(pending.getBytes(StandardCharsets.UTF_8));
        } catch (Exception e) {
            toast("Save failed. Choose another location.");
            return;
        }
        toast("JSON saved");
    }
}
