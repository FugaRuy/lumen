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
    private static final int ID = 1;
    private static volatile boolean running;
    /** Asked for, and not stopped since. Android closes an app whose service is stopped before it could show itself. */
    private static volatile boolean wanted;
    private static volatile String title = "", text = "", can = "";
    private static volatile int percent = -1;

    /** What the notification says, here and in Loading (src/card.rs): {"far": 42, "title": …, "text": …, "can": its button}. */
    static void says(org.json.JSONObject o) { title = o.optString("title"); text = o.optString("text"); can = o.optString("can"); percent = o.optInt("far", -1); }

    /** Starts it, or changes what it says. False: Android doesn't allow it now. */
    static boolean show(Context c) {
        wanted = true;
        try {
            KeepAlive k = it;
            if (running && k != null) k.stayAwake(percent != -2);
            if (running) c.getSystemService(NotificationManager.class).notify(ID, note(c));
            else c.startForegroundService(new Intent(c, KeepAlive.class));
            return true;
        } catch (Exception e) { return false; }
    }

    /** Night.java: big downloads go on without a screen. */
    static void night(Context c) {
        title = "Looking at your downloads"; text = ""; can = "";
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
        Notification.Builder b = new Notification.Builder(c, CHANNEL)
                .setSmallIcon(R.drawable.ic_notif)
                .setContentTitle(title.isEmpty() ? "Lumen" : title)
                .setContentIntent(list(c))
                .setOngoing(true)
                .setShowWhen(false)
                .setOnlyAlertOnce(true);
        if (!text.isEmpty()) b.setContentText(text);
        if (percent >= 0) b.setProgress(100, percent, false);
        if ("pause".equals(can)) b.addAction(button(c, "Pause", "pause"));
        if ("stop".equals(can)) b.addAction(button(c, "Stop sharing", "stop"));
        return b.build();
    }
    /** A tap: the list of downloads. */
    private static PendingIntent list(Context c) { return Sys.to(c, 11, "{\"to\":\"downloads\"}"); }
    private static Notification.Action button(Context c, String label, String what) {
        PendingIntent p = PendingIntent.getBroadcast(c, 20 + what.length(), new Intent(c, Night.class).setAction(Night.CARD + what), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        return new Notification.Action.Builder(null, label, p).build();
    }

    /** Paused with the button: nothing goes on, so this one can be swiped away. Its button starts them again. */
    static void paused(Context c, org.json.JSONObject o) {
        channel(c);
        Notification.Builder b = new Notification.Builder(c, CHANNEL)
                .setSmallIcon(R.drawable.ic_notif)
                .setContentTitle(o.optString("title"))
                .setContentText(o.optString("text"))
                .setContentIntent(list(c))
                .setShowWhen(false)
                .setAutoCancel(true)
                .addAction(button(c, "Go on", "resume"));
        c.getSystemService(NotificationManager.class).notify(REST, b.build());
    }
    /** They go on, or there are none left. */
    static void notPaused(Context c, boolean yes) { if (yes) c.getSystemService(NotificationManager.class).cancel(REST); }
    private static final int REST = 101;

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
                .setStyle(new Notification.BigTextStyle().bigText("Android allows 6 hours a day in the background. Open Lumen to go on."))
                .setContentIntent(list(this))
                .setAutoCancel(true)
                .build();
        getSystemService(NotificationManager.class).notify(REST, n);
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && Night.GO.equals(intent.getAction())) new Thread(() -> Night.work(this), "lumen-night").start();
        return START_NOT_STICKY;
    }
}
