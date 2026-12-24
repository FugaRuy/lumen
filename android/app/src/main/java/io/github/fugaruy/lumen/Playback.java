package io.github.fugaruy.lumen;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import java.util.concurrent.ConcurrentLinkedQueue;

/**
 * Music playing in the background: the notification with its controls, the lock screen, headphone
 * buttons and Bluetooth (one MediaSession), and audio focus (pause for calls and other apps).
 * The music itself plays in the Rust app (mpv); this only shows what's playing and passes button
 * presses back. The Rust side calls update()/stop() and reads presses with poll().
 */
public class Playback extends Service {
    private static final String CHANNEL = "lumen-music";
    private static final ConcurrentLinkedQueue<String> presses = new ConcurrentLinkedQueue<>();
    /** Android's main thread: the session, focus and notification are only touched there. */
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static MediaSession session;
    private static AudioManager audio;
    private static AudioFocusRequest focus;
    /** Hears the headphones going away while music plays. */
    private static android.content.BroadcastReceiver noisy;
    private static Playback running;
    private static String lastArt = "";
    private static Bitmap art;
    // What's playing (kept so the service can show it when it starts).
    private static String title = "", artist = "", album = "", artPath = "";
    private static boolean playing;
    private static long pos, dur;

    /** The next button press ("play", "pause", "next", "previous", "stop", "seek:<ms>"), or "". */
    public static String poll() { String s = presses.poll(); return s == null ? "" : s; }

    public static void update(Context c, String t, String ar, String al, String ap, boolean p, long positionMs, long durationMs) {
        Context app = c.getApplicationContext();
        MAIN.post(() -> {
            try {
                title = t; artist = ar; album = al; artPath = ap; playing = p; pos = positionMs; dur = durationMs;
                if (session == null) setUp(app);
                if (p) takeFocus(app);
                noisy = Watching.headphones(app, p, noisy, () -> presses.add("pause"));
                show(app);
                if (running == null) {
                    Intent i = new Intent(app, Playback.class);
                    if (Build.VERSION.SDK_INT >= 26) app.startForegroundService(i); else app.startService(i);
                } else {
                    running.post();
                }
            } catch (Exception e) {
                android.util.Log.w("Lumen", "music notification: " + e);
            }
        });
    }

    public static void stop(Context c) {
        MAIN.post(() -> {
            playing = false;
            noisy = Watching.headphones(c.getApplicationContext(), false, noisy, null);
            if (session != null) { session.setActive(false); }
            if (audio != null && focus != null) audio.abandonAudioFocusRequest(focus);
            if (running != null) { running.stopForeground(STOP_FOREGROUND_REMOVE); running.stopSelf(); }
        });
    }

    private static void setUp(Context app) {
        session = new MediaSession(app, "Lumen");
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { presses.add("play"); }
            @Override public void onPause() { presses.add("pause"); }
            @Override public void onSkipToNext() { presses.add("next"); }
            @Override public void onSkipToPrevious() { presses.add("previous"); }
            @Override public void onStop() { presses.add("stop"); }
            @Override public void onSeekTo(long ms) { presses.add("seek:" + ms); }
        }, MAIN);
        Intent open = app.getPackageManager().getLaunchIntentForPackage(app.getPackageName());
        session.setSessionActivity(PendingIntent.getActivity(app, 10, open, PendingIntent.FLAG_IMMUTABLE));
        audio = (AudioManager) app.getSystemService(Context.AUDIO_SERVICE);
        AudioAttributes attrs = new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build();
        focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(attrs)
                .setOnAudioFocusChangeListener(change -> {
                    if (change == AudioManager.AUDIOFOCUS_LOSS) presses.add("pause");
                    else if (change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) presses.add("focus-pause");
                    else if (change == AudioManager.AUDIOFOCUS_GAIN) presses.add("resume-after-focus");
                }, MAIN)
                .build();
        NotificationManager nm = app.getSystemService(NotificationManager.class);
        NotificationChannel ch = new NotificationChannel(CHANNEL, "Music", NotificationManager.IMPORTANCE_LOW);
        ch.setShowBadge(false);
        nm.createNotificationChannel(ch);
    }

    private static void takeFocus(Context app) { if (audio != null && focus != null) audio.requestAudioFocus(focus); }

    private static void show(Context app) {
        if (!artPath.equals(lastArt)) {
            lastArt = artPath;
            art = artPath.isEmpty() ? null : BitmapFactory.decodeFile(artPath);
        }
        MediaMetadata.Builder m = new MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
                .putString(MediaMetadata.METADATA_KEY_ALBUM, album)
                .putLong(MediaMetadata.METADATA_KEY_DURATION, dur);
        if (art != null) m.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, art);
        session.setMetadata(m.build());
        session.setPlaybackState(new PlaybackState.Builder()
                .setActions(PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE
                        | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS | PlaybackState.ACTION_SEEK_TO | PlaybackState.ACTION_STOP)
                .setState(playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED, pos, playing ? 1f : 0f)
                .build());
        session.setActive(true);
    }

    private Notification build() {
        Intent open = getPackageManager().getLaunchIntentForPackage(getPackageName());
        PendingIntent pi = PendingIntent.getActivity(this, 11, open, PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder b = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_notif)
                .setContentTitle(title)
                .setContentText(artist)
                .setContentIntent(pi)
                .setOngoing(playing)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .addAction(action(android.R.drawable.ic_media_previous, "Previous", "previous", 1))
                .addAction(playing ? action(android.R.drawable.ic_media_pause, "Pause", "pause", 2) : action(android.R.drawable.ic_media_play, "Play", "play", 2))
                .addAction(action(android.R.drawable.ic_media_next, "Next", "next", 3))
                .setStyle(new Notification.MediaStyle().setMediaSession(session.getSessionToken()).setShowActionsInCompactView(0, 1, 2));
        if (art != null) b.setLargeIcon(art);
        return b.build();
    }

    private Notification.Action action(int icon, String label, String what, int code) {
        Intent i = new Intent(this, Playback.class).setAction(what);
        PendingIntent p = PendingIntent.getService(this, code, i, PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Action.Builder(android.graphics.drawable.Icon.createWithResource(this, icon), label, p).build();
    }

    private void post() {
        Notification n = build();
        if (Build.VERSION.SDK_INT >= 29) startForeground(2, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        else startForeground(2, n);
    }

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public void onCreate() { super.onCreate(); running = this; post(); }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && intent.getAction() != null) presses.add(intent.getAction());
        post();
        return START_NOT_STICKY;
    }

    @Override public void onDestroy() { running = null; super.onDestroy(); }
}
