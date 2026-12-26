package io.github.fugaruy.lumen;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.os.Handler;
import android.os.Looper;
import java.util.concurrent.ConcurrentLinkedQueue;

/**
 * The sound of a video, as Android expects it from every player: other apps stop when it starts, it waits for a call or
 * another app's sound, and it pauses when the headphones go (otherwise the speaker would suddenly take over).
 * The Rust player says when it plays and reads what happened with event(): "pause", "wait" (for now) or "go on".
 */
public class Watching {
    private static final ConcurrentLinkedQueue<String> events = new ConcurrentLinkedQueue<>();
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static AudioManager audio;
    private static AudioFocusRequest focus;
    private static BroadcastReceiver noisy;

    // ---------------- buttons elsewhere: headphones, a car, the small window ----------------

    private static android.media.session.MediaSession session;
    private static boolean plays;
    private static BroadcastReceiver taps;
    private static final String TAP = "io.github.fugaruy.lumen.WATCH";

    /** What's playing, for Bluetooth and headphone buttons. (No notification: a video isn't music in the background.) */
    public static void now(Activity a, String title, String sub, boolean on, long posMs, long durMs) {
        Context app = a.getApplicationContext();
        MAIN.post(() -> {
            try {
                if (session == null) {
                    session = new android.media.session.MediaSession(app, "Lumen video");
                    session.setCallback(new android.media.session.MediaSession.Callback() {
                        @Override public void onPlay() { events.add("play"); }
                        @Override public void onPause() { events.add("pause"); }
                        @Override public void onStop() { events.add("pause"); }
                        @Override public void onSkipToNext() { events.add("next"); }
                        @Override public void onSkipToPrevious() { events.add("previous"); }
                        @Override public void onFastForward() { events.add("skip:10"); }
                        @Override public void onRewind() { events.add("skip:-10"); }
                        @Override public void onSeekTo(long ms) { events.add("seek:" + ms); }
                    }, MAIN);
                }
                session.setMetadata(new android.media.MediaMetadata.Builder().putString(android.media.MediaMetadata.METADATA_KEY_TITLE, title)
                        .putString(android.media.MediaMetadata.METADATA_KEY_ARTIST, sub).putLong(android.media.MediaMetadata.METADATA_KEY_DURATION, durMs).build());
                session.setPlaybackState(new android.media.session.PlaybackState.Builder()
                        .setActions(android.media.session.PlaybackState.ACTION_PLAY | android.media.session.PlaybackState.ACTION_PAUSE | android.media.session.PlaybackState.ACTION_PLAY_PAUSE
                                | android.media.session.PlaybackState.ACTION_SKIP_TO_NEXT | android.media.session.PlaybackState.ACTION_SKIP_TO_PREVIOUS | android.media.session.PlaybackState.ACTION_SEEK_TO
                                | android.media.session.PlaybackState.ACTION_FAST_FORWARD | android.media.session.PlaybackState.ACTION_REWIND)
                        .setState(on ? android.media.session.PlaybackState.STATE_PLAYING : android.media.session.PlaybackState.STATE_PAUSED, posMs, on ? 1f : 0f).build());
                session.setActive(true);
                if (plays != on) { plays = on; Sys.refreshSmall(a); }
            } catch (Exception e) { android.util.Log.w("Lumen", "video buttons: " + e); }
        });
    }

    /** The buttons in the small window: 10 seconds back, play or pause, 10 seconds on. */
    static java.util.List<android.app.RemoteAction> actions(Activity a) {
        Context app = a.getApplicationContext();
        if (taps == null) {
            taps = new BroadcastReceiver() { @Override public void onReceive(Context c, Intent i) { String w = i.getStringExtra("what"); if (w != null) events.add(w); } };
            IntentFilter f = new IntentFilter(TAP);
            if (android.os.Build.VERSION.SDK_INT >= 33) app.registerReceiver(taps, f, Context.RECEIVER_NOT_EXPORTED); else app.registerReceiver(taps, f);
        }
        java.util.List<android.app.RemoteAction> l = new java.util.ArrayList<>();
        l.add(action(app, R.drawable.ic_back10, "10 seconds back", "skip:-10", 1));
        l.add(plays ? action(app, android.R.drawable.ic_media_pause, "Pause", "toggle", 2) : action(app, android.R.drawable.ic_media_play, "Play", "toggle", 2));
        l.add(action(app, R.drawable.ic_forward10, "10 seconds on", "skip:10", 3));
        return l;
    }
    private static android.app.RemoteAction action(Context c, int icon, String name, String what, int code) {
        android.app.PendingIntent p = android.app.PendingIntent.getBroadcast(c, code, new Intent(TAP).setPackage(c.getPackageName()).putExtra("what", what), android.app.PendingIntent.FLAG_IMMUTABLE | android.app.PendingIntent.FLAG_UPDATE_CURRENT);
        return new android.app.RemoteAction(android.graphics.drawable.Icon.createWithResource(c, icon), name, name, p);
    }

    public static String event(Activity a) { String s = events.poll(); return s == null ? "" : s; }

    /** It plays (again), or it's paused. */
    public static void playing(Activity a, boolean on) {
        Context app = a.getApplicationContext();
        MAIN.post(() -> {
            try {
                noisy = headphones(app, on, noisy, () -> events.add("pause"));
                if (!on) return; // (paused for a call: the sound is still asked for, to hear when it's over)
                if (focus == null) {
                    audio = (AudioManager) app.getSystemService(Context.AUDIO_SERVICE);
                    focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                            .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build())
                            .setOnAudioFocusChangeListener(change -> {
                                if (change == AudioManager.AUDIOFOCUS_LOSS) events.add("pause");
                                else if (change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) events.add("wait");
                                else if (change == AudioManager.AUDIOFOCUS_GAIN) events.add("go on");
                                // (a short sound of another app: Android turns the video down by itself)
                            }, MAIN)
                            .build();
                }
                if (audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_FAILED) events.add("pause"); // e.g. during a call
            } catch (Exception e) {
                android.util.Log.w("Lumen", "video sound: " + e);
            }
        });
    }

    /** The player is closed. */
    public static void done(Activity a) {
        Context app = a.getApplicationContext();
        MAIN.post(() -> {
            noisy = headphones(app, false, noisy, null);
            if (audio != null && focus != null) audio.abandonAudioFocusRequest(focus);
            if (session != null) { session.setActive(false); session.release(); session = null; }
            plays = false;
            events.clear();
        });
    }

    /** Listens for the headphones going away while something plays (music uses it too). Returns the listener. */
    static BroadcastReceiver headphones(Context app, boolean on, BroadcastReceiver now, Runnable gone) {
        if (on == (now != null)) return now;
        if (!on) { app.unregisterReceiver(now); return null; }
        BroadcastReceiver r = new BroadcastReceiver() {
            @Override public void onReceive(Context c, Intent i) { if (AudioManager.ACTION_AUDIO_BECOMING_NOISY.equals(i.getAction())) gone.run(); }
        };
        app.registerReceiver(r, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
        return r;
    }
}
