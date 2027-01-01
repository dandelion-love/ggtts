package dev.ggtts.fold8;

import android.app.*;
import android.content.*;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.widget.Toast;

import java.io.File;
import java.util.Locale;

public final class ModelPanel {
    private static String size(long bytes) {
        return String.format(Locale.US, "%.1f MB", bytes / 1000000.0);
    }

    public static void open(Activity a) {
        if (ModelService.active != null) {
            new AlertDialog.Builder(a)
                    .setTitle("Working in background")
                    .setMessage("See notifications for progress.")
                    .setPositiveButton("Keep going", null)
                    .setNegativeButton(
                            "Cancel transfer",
                            (d, w) -> a.stopService(new Intent(a, ModelService.class)))
                    .show();
            return;
        }
        try {
            ModelFile[] files = ModelFile.load(a.getAssets().open("models.json"), a.getFilesDir());
            String[] labels = new String[files.length];
            for (int i = 0; i < files.length; i++) {
                ModelFile f = files[i];
                new File(f.target.getPath() + ".part").delete();
                labels[i] =
                        f.name + "\n" + size(f.bytes) + (f.target.exists() ? " · On device" : "");
            }
            String last = a.getSharedPreferences("model_files", 0).getString("last", "");
            new AlertDialog.Builder(a)
                    .setTitle("Optional files · storage test only")
                    .setItems(labels, (d, i) -> confirm(a, files[i], i))
                    .setNegativeButton("Close", null)
                    .show();
            if (!last.isEmpty()) Toast.makeText(a, last, Toast.LENGTH_LONG).show();
        } catch (Exception e) {
            Toast.makeText(a, "Model catalog unavailable", Toast.LENGTH_LONG).show();
        }
    }

    private static void confirm(Activity a, ModelFile f, int index) {
        boolean check = f.target.exists();
        AlertDialog.Builder b =
                new AlertDialog.Builder(a)
                        .setTitle(f.name)
                        .setMessage(
                                "Liquid AI · LFM 1.0 licence\n"
                                        + size(f.bytes)
                                        + " · "
                                        + size(a.getFilesDir().getUsableSpace())
                                        + " free\n\n"
                                        + (check
                                                ? "Check the local copy offline or delete only this"
                                                      + " test file."
                                                : "Download from Hugging Face using your current"
                                                      + " connection? Wi-Fi recommended. Allow 64"
                                                      + " MiB extra free space.")
                                        + "\n\n"
                                        + "This build checks files only. No model is needed for the"
                                        + " fixture tests.")
                        .setNegativeButton("Back", null);
        if (check)
            b.setNeutralButton(
                    "Delete file",
                    (d, w) ->
                            Toast.makeText(
                                            a,
                                            f.target.delete() ? "Removed" : "Could not delete file",
                                            Toast.LENGTH_SHORT)
                                    .show());
        else
            b.setNeutralButton(
                    "Licence",
                    (d, w) -> {
                        try {
                            a.startActivity(
                                    new Intent(
                                            Intent.ACTION_VIEW,
                                            Uri.parse(
                                                    f.repo + "/blob/" + f.revision + "/LICENSE")));
                        } catch (ActivityNotFoundException e) {
                            Toast.makeText(a, "No browser found", Toast.LENGTH_SHORT).show();
                        }
                    });
        b.setPositiveButton(
                        check ? "Verify offline" : "Download",
                        (d, w) -> {
                            if (!check && !f.hasSpace()) {
                                Toast.makeText(a, "Free up storage and retry", Toast.LENGTH_LONG)
                                        .show();
                                return;
                            }
                            if (Build.VERSION.SDK_INT >= 33
                                    && a.checkSelfPermission(
                                                    android.Manifest.permission.POST_NOTIFICATIONS)
                                            != PackageManager.PERMISSION_GRANTED) {
                                a.requestPermissions(
                                        new String[] {
                                            android.Manifest.permission.POST_NOTIFICATIONS
                                        },
                                        1505);
                            }
                            try {
                                a.startForegroundService(
                                        new Intent(a, ModelService.class)
                                                .putExtra("index", index)
                                                .putExtra("verify", check));
                            } catch (RuntimeException e) {
                                Toast.makeText(
                                                a,
                                                "Could not start transfer. Retry with the app"
                                                    + " open.",
                                                Toast.LENGTH_LONG)
                                        .show();
                            }
                        })
                .show();
    }
}
