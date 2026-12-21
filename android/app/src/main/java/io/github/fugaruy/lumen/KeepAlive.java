package io.github.fugaruy.lumen;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

/**
 * The only Java in Lumen. Android lets an app keep working in the background (downloads,
 * torrents) only through a foreground service, and services must be declared in Java. This one
 * does nothing itself: it shows the "Lumen" notification so Android keeps the app's process — where
 * the Rust engine runs — alive. Started by the Rust code (android.rs).
 */
public class KeepAlive extends Service {
    private static final String CHANNEL = "lumen";
    private static final String QUIT = "io.github.fugaruy.lumen.QUIT";

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public void onCreate() {
        super.onCreate();
        NotificationManager nm = getSystemService(NotificationManager.class);
        NotificationChannel ch = new NotificationChannel(CHANNEL, "Lumen in the background", NotificationManager.IMPORTANCE_LOW);
        ch.setDescription("Keeps downloads going while you use other apps");
        ch.setShowBadge(false);
        nm.createNotificationChannel(ch);
        Intent open = getPackageManager().getLaunchIntentForPackage(getPackageName());
        PendingIntent pi = PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE);
        PendingIntent qi = PendingIntent.getService(this, 1, new Intent(this, KeepAlive.class).setAction(QUIT), PendingIntent.FLAG_IMMUTABLE);
        Notification n = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_notif)
                .setContentTitle("Lumen")
                .setContentText("Downloads keep going in the background")
                .setContentIntent(pi)
                .setOngoing(true)
                .addAction(new Notification.Action.Builder(null, "Quit", qi).build())
                .build();
        if (Build.VERSION.SDK_INT >= 29) startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        else startForeground(1, n);
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && QUIT.equals(intent.getAction())) {
            stopForeground(STOP_FOREGROUND_REMOVE);
            stopSelf();
            android.os.Process.killProcess(android.os.Process.myPid()); // quits Lumen completely
        }
        return START_NOT_STICKY;
    }
}
