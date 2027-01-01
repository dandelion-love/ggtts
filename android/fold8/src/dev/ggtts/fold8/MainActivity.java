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
    private static volatile String error;
    private SharedPreferences prefs;
    private LinearLayout page;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable refresh = this::render;
    private String revision;
    private Fixtures suite;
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
        handler.removeCallbacks(refresh);
        page.removeAllViews();
        line(page, "GGTTS    /    FOLD LAB     •     0.1.0", 13, GREEN, true);
        line(page, "Cantonese delivery", 29, INK, true);
        line(
                page,
                "Compare neutral delivery with rules that look for dialogue cues. This build runs"
                    + " text controls only. No speech or model inference.",
                15,
                MUTE,
                false);
        if (error != null) line(page, error, 15, 0xff9f351d, true);
        if (suite == null) return;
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
                            "False interventions on neutral text   "
                                    + pct(r, "false_intervention_rate"),
                            14,
                            WHITE,
                            false);
                    line(
                            result,
                            "Speaker accuracy   " + pct(r, "speaker_accuracy"),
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
                                                    + " fixture hash, case IDs, predictions and"
                                                    + " scores. Nothing is uploaded.\n\n"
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
            action(page, "Cancel run", false, () -> stop = true);
            handler.postDelayed(refresh, 80);
            return;
        }
        LinearLayout controls = card(WHITE);
        line(controls, "Run offline", 19, INK, true);
        line(
                controls,
                "No download required. Each run replaces the last local report. Save it first to"
                    + " keep a copy.",
                14,
                MUTE,
                false);
        action(
                controls,
                "Quick check  ·  " + suite.cases(true).size() + " cases",
                true,
                () -> start(true));
        action(
                controls,
                "Full comparison  ·  " + suite.cases(false).size() + " cases",
                false,
                () -> start(false));
        LinearLayout files = card(WHITE);
        ActivityManager.MemoryInfo m = new ActivityManager.MemoryInfo();
        getSystemService(ActivityManager.class).getMemoryInfo(m);
        line(files, "Optional model files", 18, INK, true);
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
        line(files, "Storage test only. Downloads do not change the scores.", 14, MUTE, false);
        action(files, "Manage files", false, () -> ModelPanel.open(this));
        line(
                page,
                "Local test build   ·   " + revision.substring(0, Math.min(10, revision.length())),
                12,
                MUTE,
                false);
    }

    private void start(boolean smoke) {
        if (running) return;
        running = true;
        stop = false;
        error = null;
        new Thread(
                        () -> {
                            try {
                                Run run = new Run(suite, smoke, revision, hash);
                                run.report
                                        .put("app_version", "0.1.0")
                                        .put("android_api", Build.VERSION.SDK_INT);
                                if (!prefs.edit()
                                        .putString(CURRENT, run.report.toString())
                                        .commit()) throw new IOException();
                                do {
                                    if (stop) run.report.put("status", "cancelled");
                                    else run.step();
                                    if (!prefs.edit()
                                            .putString(CURRENT, run.report.toString())
                                            .commit()) throw new IOException();
                                } while ("running".equals(run.report.getString("status")));
                            } catch (Exception e) {
                                error = "Run failed. Check storage and retry.";
                            } finally {
                                running = false;
                            }
                        },
                        "fold-controls")
                .start();
        render();
    }

    private void inspect(JSONObject j) {
        try {
            JSONArray rows = j.getJSONArray("rows");
            StringBuilder s = new StringBuilder();
            List<Fixtures.Case> cases = suite.cases("smoke".equals(j.getString("mode")));
            for (int i = 0; i < rows.length(); i++) {
                JSONObject r = rows.getJSONObject(i);
                s.append(r.getString("id"))
                        .append("   ·   ")
                        .append(r.getString("rule"))
                        .append("\n");
                if (i < cases.size() && cases.get(i).id.equals(r.getString("id")))
                    s.append(cases.get(i).context).append("\n").append(cases.get(i).target);
                s.append("\n\n");
            }
            new AlertDialog.Builder(this)
                    .setTitle("Rule predictions")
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
                        .putExtra(Intent.EXTRA_TITLE, "fold-controls.json");
        try {
            startActivityForResult(picker, 1);
        } catch (ActivityNotFoundException e) {
            toast("No document picker available");
        }
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        super.onActivityResult(code, result, data);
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
