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
