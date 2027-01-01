package dev.ggtts.fold8;

import android.app.*;
import android.content.*;
import android.os.*;

import java.io.*;
import java.net.URL;

import javax.net.ssl.HttpsURLConnection;

public final class ModelService extends Service {
    private static final String CHANNEL = "model-transfer";
    private static final int PROGRESS = 151;
    private static final int RESULT = 152;
    private NotificationManager notices;
    static volatile Thread active;
    private Thread worker;
    private volatile HttpsURLConnection connection;

    public IBinder onBind(Intent intent) {
        return null;
    }

    private Notification message(String text, int progress) {
        Notification.Builder b =
                new Notification.Builder(this, CHANNEL)
                        .setSmallIcon(
                                progress < 0
                                        ? android.R.drawable.stat_sys_download_done
                                        : android.R.drawable.stat_sys_download)
                        .setOnlyAlertOnce(true)
                        .setContentTitle("Fold8 model files")
                        .setContentText(text);
        if (progress >= 0) b.setProgress(100, progress, false).setOngoing(true);
        Intent open = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (open != null)
            b.setContentIntent(
                    PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE));
        return b.build();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (worker != null) return START_NOT_STICKY;
        notices = getSystemService(NotificationManager.class);
        notices.createNotificationChannel(
                new NotificationChannel(
                        CHANNEL, "Model downloads", NotificationManager.IMPORTANCE_LOW));
        startForeground(PROGRESS, message("Preparing model file", 0));
        worker =
                new Thread(
                        () -> {
                            String result;
                            try {
                                ModelFile file =
                                        ModelFile.load(
                                                getAssets().open("models.json"), getFilesDir())[
                                                intent.getIntExtra("index", -1)];
                                boolean check = intent.getBooleanExtra("verify", false);
                                transfer(file, check);
                                result = "Verified " + file.name;
                            } catch (Exception error) {
                                result =
                                        "Transfer failed. Check space and connection or remove a"
                                            + " damaged file and retry.";
                            }
                            if (Thread.currentThread().isInterrupted()) {
                                result = "Transfer cancelled. Retry from Manage files.";
                            }
                            getSharedPreferences("model_files", 0)
                                    .edit()
                                    .putString("last", result)
                                    .apply();
                            notices.notify(RESULT, message(result, -1));
                            new Handler(Looper.getMainLooper())
                                    .post(
                                            () -> {
                                                if (active == worker) active = null;
                                                stopSelf();
                                            });
                        },
                        "Model transfer");
        active = worker;
        worker.start();
        return START_NOT_STICKY;
    }

    private void transfer(ModelFile file, boolean check) throws IOException {
        if (check) {
            try (InputStream in = new FileInputStream(file.target)) {
                file.verify(
                        in,
                        null,
                        n -> notices.notify(PROGRESS, message("Checking " + file.name, n)));
            }
            return;
        }
        if (!file.hasSpace()) throw new IOException("Insufficient space");
        HttpsURLConnection net = (HttpsURLConnection) new URL(file.url()).openConnection();
        connection = net;
        try {
            net.setConnectTimeout(20000);
            net.setReadTimeout(30000);
            net.setRequestProperty("Accept-Encoding", "identity");
            if (net.getResponseCode() != 200) throw new IOException("Download unavailable");
            try (InputStream in = net.getInputStream()) {
                file.install(in, n -> notices.notify(PROGRESS, message(file.name, n)));
            }
        } finally {
            net.disconnect();
            connection = null;
        }
    }

    @Override
    public void onTimeout(int startId, int fgsType) {
        stopSelf();
    }

    @Override
    public void onDestroy() {
        if (worker != null) worker.interrupt();
        HttpsURLConnection net = connection;
        if (net != null) new Thread(net::disconnect).start();
        stopForeground(STOP_FOREGROUND_REMOVE);
        super.onDestroy();
    }
}
