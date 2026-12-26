package io.github.fugaruy.lumen;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

/**
 * Android lets an app keep working in the background (downloads, torrents) only through a
 * foreground service, and services must be declared in Java. This one does nothing itself: it shows
 * the notification with the progress, so Android keeps the app's process — where the Rust engine
 * runs — alive. The Rust side (app/src/keep.rs) starts it when something is downloading and stops
 * it when that's done.
 */
public class KeepAlive extends Service {
    private static final String CHANNEL = "lumen";
    private static final String QUIT = "io.github.fugaruy.lumen.QUIT";
    private static final int ID = 1;
    private static volatile boolean running;
    /** Asked for, and not stopped since. Android closes an app whose service is stopped before it could show itself. */
    private static volatile boolean wanted;
    private static volatile String text = "";
    private static volatile int percent = -1;

    /** What the notification says, here and in Loading. */
    static void says(String what, int pct) { text = what; percent = pct; }

    /** Starts it, or changes what it says. False: Android doesn't allow it now. */
    static boolean show(Context c, String what, int pct) {
        says(what, pct);
        wanted = true;
        try {
            KeepAlive k = it;
            if (running && k != null) k.stayAwake(pct != -2);
            if (running) c.getSystemService(NotificationManager.class).notify(ID, note(c));
            else c.startForegroundService(new Intent(c, KeepAlive.class));
            return true;
        } catch (Exception e) { return false; }
    }

    /** Night.java: big downloads go on without a screen. */
    static void night(Context c) {
        text = "Looking at tonight's downloads";
        percent = -1;
        wanted = true;
        try { c.startForegroundService(new Intent(c, KeepAlive.class).setAction(Night.GO)); } catch (Exception e) { android.util.Log.w("Lumen", "night: " + e); }
    }

    static void stop(Context c) {
        wanted = false;
        if (!running) return; // (it stops itself once it has started)
        try { c.stopService(new Intent(c, KeepAlive.class)); } catch (Exception e) { }
    }

    static Notification note(Context c) {
        Intent open = c.getPackageManager().getLaunchIntentForPackage(c.getPackageName());
        PendingIntent pi = PendingIntent.getActivity(c, 0, open, PendingIntent.FLAG_IMMUTABLE);
        PendingIntent qi = PendingIntent.getService(c, 1, new Intent(c, KeepAlive.class).setAction(QUIT), PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder b = new Notification.Builder(c, CHANNEL)
                .setSmallIcon(R.drawable.ic_notif)
                .setContentTitle(text.isEmpty() ? "Lumen" : text)
                .setContentIntent(pi)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .addAction(new Notification.Action.Builder(null, "Quit", qi).build());
        if (percent >= 0) b.setProgress(100, percent, false);
        return b.build();
    }

    static void channel(Context c) {
        NotificationChannel ch = new NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW);
        ch.setDescription("Progress, while you use other apps");
        ch.setShowBadge(false);
        c.getSystemService(NotificationManager.class).createNotificationChannel(ch);
    }

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public void onCreate() {
        super.onCreate();
        channel(this);
        try {
            if (Build.VERSION.SDK_INT >= 29) startForeground(ID, note(this), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            else startForeground(ID, note(this));
            running = true;
            it = this;
            stayAwake(percent != -2);
            if (!wanted) stopSelf();
        } catch (Exception e) { // Android 15: the 6 hours for today are used up
            stopSelf();
        }
    }

    private static volatile KeepAlive it;
    private android.os.PowerManager.WakeLock awake;
    private android.net.wifi.WifiManager.WifiLock wifi;
    /** Without this the phone's processor falls asleep with the screen off, and downloads stand still. While they only wait
        (for Wi-Fi, for the VPN) it may sleep: another network wakes it up. */
    private synchronized void stayAwake(boolean yes) {
        try {
            if (!yes) {
                if (awake != null && awake.isHeld()) awake.release();
                if (wifi != null && wifi.isHeld()) wifi.release();
                return;
            }
            if (awake == null) { awake = getSystemService(android.os.PowerManager.class).newWakeLock(android.os.PowerManager.PARTIAL_WAKE_LOCK, "lumen:downloads"); awake.setReferenceCounted(false); }
            if (!awake.isHeld()) awake.acquire(6 * 3600_000L);
            android.net.wifi.WifiManager w = getApplicationContext().getSystemService(android.net.wifi.WifiManager.class);
            if (wifi == null && w != null) { wifi = w.createWifiLock(android.net.wifi.WifiManager.WIFI_MODE_FULL_HIGH_PERF, "lumen:downloads"); wifi.setReferenceCounted(false); }
            if (wifi != null && !wifi.isHeld()) wifi.acquire();
        } catch (Exception e) { android.util.Log.w("Lumen", "staying awake: " + e); }
    }
    @Override public void onDestroy() {
        running = false;
        it = null;
        stayAwake(false);
        super.onDestroy();
    }

    /** Android 15 allows 6 hours a day in the background; an app that goes on after this call is closed by force. */
    @Override public void onTimeout(int startId, int type) {
        stopForeground(STOP_FOREGROUND_REMOVE);
        stopSelf();
        Notification n = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_notif)
                .setContentTitle("Downloads are waiting")
                .setContentText("Android allows 6 hours a day in the background. Open Lumen to go on.")
                .setContentIntent(PendingIntent.getActivity(this, 0, getPackageManager().getLaunchIntentForPackage(getPackageName()), PendingIntent.FLAG_IMMUTABLE))
                .setAutoCancel(true)
                .build();
        getSystemService(NotificationManager.class).notify(ID + 100, n);
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && QUIT.equals(intent.getAction())) {
            stopForeground(STOP_FOREGROUND_REMOVE);
            stopSelf();
            Loading.stop(this);
            android.os.Process.killProcess(android.os.Process.myPid()); // quits Lumen completely
        }
        if (intent != null && Night.GO.equals(intent.getAction())) new Thread(() -> Night.work(this), "lumen-night").start();
        return START_NOT_STICKY;
    }
}
