package io.github.fugaruy.lumen;

import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.util.Log;
import android.view.KeyEvent;

/** Play on a headset (or in the car) while no player runs: Limusic or Aeri goes on with what it played last. Both have a receiver for this from the player
 *  library, but that one breaks when there are two players in one app. So this one, that knows which of them you opened last. */
public final class HeadsetButtons extends BroadcastReceiver {
    private static final String LIMUSIC = "com.simohypers.limusic.media3.service.SimpleMediaService", AERI = "io.github.grapedjuice.ytmrs.player.PlaybackService";

    static void opened(Context c, String id) { c.getSharedPreferences("music_apps", Context.MODE_PRIVATE).edit().putString("last", id).apply(); }

    @Override public void onReceive(Context c, Intent i) {
        if (i == null || !Intent.ACTION_MEDIA_BUTTON.equals(i.getAction())) return;
        KeyEvent k = i.getParcelableExtra(Intent.EXTRA_KEY_EVENT);
        if (k == null || k.getAction() != KeyEvent.ACTION_DOWN || k.getRepeatCount() != 0) return;
        int code = k.getKeyCode();
        if (code != KeyEvent.KEYCODE_MEDIA_PLAY && code != KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE && code != KeyEvent.KEYCODE_HEADSETHOOK) return;
        String last = c.getSharedPreferences("music_apps", Context.MODE_PRIVATE).getString("last", "");
        if (last.isEmpty() || Build.VERSION.SDK_INT < 28) return;
        Intent s = new Intent().setComponent(new ComponentName(c, last.equals("aeri") ? AERI : LIMUSIC));
        s.fillIn(i, 0);
        try { c.startForegroundService(s); } catch (RuntimeException e) { Log.w("Lumen", "headset: " + e); } // (Android doesn't always allow it)
    }
}
