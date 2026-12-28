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
    /** Asked for, and not stopped since: the service can take a moment to start. */
    private static boolean wanted;
    private static String lastArt = "";
    private static Bitmap art;
    // What's playing (kept so the service can show it when it starts).
    private static String title = "", artist = "", album = "", artPath = "";
    private static boolean playing;
    /** Without the phone's own media card, and so without its button for other devices (Settings → Playback). */
    private static boolean plain;
    public static void plain(Context c, boolean on) { MAIN.post(() -> { if (plain != on) { plain = on; if (running != null) running.post(); } }); }
    /** It plays on a TV or speaker, this loud (0 to 100); -1 = on this phone. */
    private static int tv = -1;
    private static android.media.VolumeProvider loud;
    private static android.net.wifi.WifiManager.WifiLock wifi;
    private static android.os.PowerManager.WakeLock awake;

    /** The phone's volume keys go to the TV, a call doesn't pause it, and the phone keeps sending with its screen off. */
    public static void tv(Context c, int level) {
        Context app = c.getApplicationContext();
        MAIN.post(() -> {
            try {
                boolean was = tv >= 0;
                tv = level;
                if (session == null) { if (level < 0) return; setUp(app); }
                if (level >= 0 && !was) {
                    audio.abandonAudioFocusRequest(focus);
                    noisy = Watching.headphones(app, false, noisy, null);
                    loud = new android.media.VolumeProvider(android.media.VolumeProvider.VOLUME_CONTROL_ABSOLUTE, 50, level / 2) {
                        @Override public void onSetVolumeTo(int v) { set(v); }
                        @Override public void onAdjustVolume(int by) { if (by != 0) set(getCurrentVolume() + Integer.signum(by) * 2); }
                        private void set(int v) { v = Math.max(0, Math.min(50, v)); setCurrentVolume(v); presses.add("volume:" + v * 2); }
                    };
                    session.setPlaybackToRemote(loud);
                    if (wifi == null) wifi = ((android.net.wifi.WifiManager) app.getSystemService(Context.WIFI_SERVICE)).createWifiLock(android.net.wifi.WifiManager.WIFI_MODE_FULL_HIGH_PERF, "lumen:tv");
                    if (awake == null) awake = ((android.os.PowerManager) app.getSystemService(Context.POWER_SERVICE)).newWakeLock(android.os.PowerManager.PARTIAL_WAKE_LOCK, "lumen:tv");
                    wifi.setReferenceCounted(false); wifi.acquire();
                    awake.setReferenceCounted(false); awake.acquire(6 * 3600 * 1000L);
                } else if (level >= 0) {
                    if (loud != null && Math.abs(loud.getCurrentVolume() - level / 2) > 1) loud.setCurrentVolume(level / 2);
                } else if (was) {
                    session.setPlaybackToLocal(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build());
                    if (wifi != null && wifi.isHeld()) wifi.release();
                    if (awake != null && awake.isHeld()) awake.release();
                }
            } catch (Exception e) { android.util.Log.w("Lumen", "playing on a TV: " + e); }
        });
    }
    /** A podcast or audiobook: 10 seconds back and 30 on, instead of the song before and after. */
    private static boolean talk;
    /** How fast it plays (the bar on the lock screen runs along), and whether you like the song (1, 0, or -1: no heart). */
    private static float speed = 1f;
    private static int like = -1;
    private static long pos, dur;

    /** The next button press ("play", "pause", "next", "previous", "stop", "seek:<ms>", "skip:<s>"), or "". */
    public static String poll() { String s = presses.poll(); return s == null ? "" : s; }

    public static void update(Context c, String t, String ar, String al, String ap, boolean p, long positionMs, long durationMs, boolean tk, float sp, int lk) {
        Context app = c.getApplicationContext();
        MAIN.post(() -> {
            try {
                boolean starts = p && !playing;
                wanted = true;
                title = t; artist = ar; album = al; artPath = ap; talk = tk; playing = p; pos = positionMs; dur = durationMs; speed = sp; like = lk;
                // Paused for ten minutes: the card stays, but Android may close Lumen when it needs the memory, and you can swipe it away.
                MAIN.removeCallbacks(letGo);
                if (!p) MAIN.postDelayed(letGo, 10 * 60_000);
                if (session == null) setUp(app);
                // (only when it starts: asking again and again would take the sound back from a call)
                if (starts && tv < 0) takeFocus(app);
                noisy = Watching.headphones(app, p && tv < 0, noisy, () -> presses.add("pause"));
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

    private static final Runnable letGo = () -> { if (running != null && !playing) running.stopForeground(STOP_FOREGROUND_DETACH); };

    public static void stop(Context c) {
        MAIN.post(() -> {
            MAIN.removeCallbacks(letGo);
            playing = false;
            wanted = false;
            noisy = Watching.headphones(c.getApplicationContext(), false, noisy, null);
            if (session != null) { session.setActive(false); }
            if (audio != null && focus != null) audio.abandonAudioFocusRequest(focus);
            if (running != null) { running.stopForeground(STOP_FOREGROUND_REMOVE); running.stopSelf(); }
            c.getApplicationContext().getSystemService(NotificationManager.class).cancel(2); // (one that was let go)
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
            @Override public void onCustomAction(String what, android.os.Bundle b) { presses.add(what); }
            // The headphones' own buttons for next and previous.
            @Override public boolean onMediaButtonEvent(Intent i) {
                android.view.KeyEvent k = i.getParcelableExtra(Intent.EXTRA_KEY_EVENT);
                int c = k == null ? 0 : k.getKeyCode();
                if (!talk || c != android.view.KeyEvent.KEYCODE_MEDIA_NEXT && c != android.view.KeyEvent.KEYCODE_MEDIA_PREVIOUS) return super.onMediaButtonEvent(i);
                if (k.getAction() == android.view.KeyEvent.ACTION_DOWN && k.getRepeatCount() == 0) presses.add(c == android.view.KeyEvent.KEYCODE_MEDIA_NEXT ? "skip:30" : "skip:-10");
                return true;
            }
        }, MAIN);
        session.setSessionActivity(toPlayer(app));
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

    /** A tap on the card: what plays, big. */
    private static PendingIntent toPlayer(Context c) {
        Intent open = new Intent(c, LumenActivity.class).setAction("news").putExtra("news", "{\"to\":\"now\"}").putExtra("key", Sys.key(c)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return PendingIntent.getActivity(c, 10, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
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
        PlaybackState.Builder st = new PlaybackState.Builder()
                .setActions(PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_SEEK_TO | PlaybackState.ACTION_STOP
                        | (talk ? 0 : PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS))
                .setState(playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED, pos, playing ? speed : 0f);
        if (talk) st.addCustomAction("skip:-10", "10 seconds back", R.drawable.ic_back10).addCustomAction("skip:30", "30 seconds on", R.drawable.ic_forward30);
        else if (like >= 0) st.addCustomAction("like", like == 1 ? "You like this" : "Like", like == 1 ? R.drawable.ic_heart_fill : R.drawable.ic_heart);
        session.setPlaybackState(st.build());
        session.setActive(true);
    }

    private Notification build() {
        Notification.Builder b = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_notif)
                .setContentTitle(title)
                .setContentText(artist)
                .setContentIntent(toPlayer(this))
                .setDeleteIntent(PendingIntent.getService(this, 6, new Intent(this, Playback.class).setAction("away"), PendingIntent.FLAG_IMMUTABLE))
                .setOngoing(playing)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .addAction(talk ? action(R.drawable.ic_back10, "10 seconds back", "skip:-10", 4) : action(android.R.drawable.ic_media_previous, "Previous", "previous", 1))
                .addAction(playing ? action(android.R.drawable.ic_media_pause, "Pause", "pause", 2) : action(android.R.drawable.ic_media_play, "Play", "play", 2))
                .addAction(talk ? action(R.drawable.ic_forward30, "30 seconds on", "skip:30", 5) : action(android.R.drawable.ic_media_next, "Next", "next", 3))
                .setStyle(plain ? new Notification.MediaStyle().setShowActionsInCompactView(0, 1, 2) : new Notification.MediaStyle().setMediaSession(session.getSessionToken()).setShowActionsInCompactView(0, 1, 2));
        if (plain) b.setOnlyAlertOnce(true).setShowWhen(false);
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
        try {
            if (Build.VERSION.SDK_INT >= 29) startForeground(2, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            else startForeground(2, n);
        } catch (IllegalStateException e) {
            // (paused for long and started again from a car or headphones, while Lumen isn't on the screen: Android can say no)
            android.util.Log.w("Lumen", "music notification: " + e);
            getSystemService(NotificationManager.class).notify(2, n);
        }
    }

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public void onCreate() {
        super.onCreate();
        running = this;
        post();
        if (!wanted) { stopForeground(STOP_FOREGROUND_REMOVE); stopSelf(); } // stopped again before it had started
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        String what = intent == null ? null : intent.getAction();
        if (what != null) presses.add(what);
        if (!"away".equals(what)) post();
        return START_NOT_STICKY;
    }

    /** Lumen was swiped away from the recent apps: music that plays goes on, paused music needs no card. */
    @Override public void onTaskRemoved(Intent i) { if (!playing) { stopForeground(STOP_FOREGROUND_REMOVE); stopSelf(); } }

    @Override public void onDestroy() { running = null; super.onDestroy(); }
}
