package io.github.fugaruy.lumen;

import android.app.Activity;
import android.app.PictureInPictureParams;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.content.pm.ActivityInfo;
import android.content.res.Configuration;
import android.media.AudioManager;
import android.os.Build;
import android.provider.Settings;
import android.util.Rational;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;

/**
 * Window and sound settings the Rust app asks for. Android only allows changing a window from its
 * own (Java) UI thread, so each call is passed on to it. No logic lives here.
 */
public final class Sys {
    private Sys() {}

    /** Hide the status and navigation bars while watching (swipe from an edge shows them briefly). */
    public static void immersive(Activity a, boolean on) {
        a.runOnUiThread(() -> {
            Window w = a.getWindow();
            if (Build.VERSION.SDK_INT >= 30) {
                WindowInsetsController c = w.getInsetsController();
                if (c == null) return;
                if (on) {
                    c.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                    c.hide(WindowInsets.Type.systemBars());
                } else {
                    c.show(WindowInsets.Type.systemBars());
                }
            } else {
                int flags = View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN;
                if (on) flags |= View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY;
                w.getDecorView().setSystemUiVisibility(flags);
            }
        });
    }

    public static void keepScreenOn(Activity a, boolean on) {
        a.runOnUiThread(() -> {
            if (on) a.getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            else a.getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        });
    }

    /** "landscape" (either way round), "portrait", "toggle", or "unspecified" (follow the phone). */
    public static void orientation(Activity a, String mode) {
        a.runOnUiThread(() -> {
            int o;
            switch (mode) {
                case "landscape": o = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE; break;
                case "portrait": o = ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT; break;
                case "toggle":
                    boolean land = a.getResources().getConfiguration().orientation == Configuration.ORIENTATION_LANDSCAPE;
                    o = land ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT : ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE;
                    break;
                default: o = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED;
            }
            a.setRequestedOrientation(o);
        });
    }

    public static void pictureInPicture(Activity a, int w, int h) {
        a.runOnUiThread(() -> {
            try {
                Rational r = new Rational(Math.max(w, 1), Math.max(h, 1));
                float f = r.floatValue();
                if (f > 2.39f) r = new Rational(239, 100); else if (f < 0.42f) r = new Rational(42, 100);
                a.enterPictureInPictureMode(new PictureInPictureParams.Builder().setAspectRatio(r).build());
            } catch (Exception ignored) { }
        });
    }

    /** Media volume, 0..1. */
    public static float volume(Activity a) {
        AudioManager am = (AudioManager) a.getSystemService(Context.AUDIO_SERVICE);
        int max = am.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
        return max > 0 ? am.getStreamVolume(AudioManager.STREAM_MUSIC) / (float) max : 0f;
    }

    public static void setVolume(Activity a, float v) {
        AudioManager am = (AudioManager) a.getSystemService(Context.AUDIO_SERVICE);
        int max = am.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
        am.setStreamVolume(AudioManager.STREAM_MUSIC, Math.round(Math.max(0f, Math.min(1f, v)) * max), 0);
    }

    /** This window's brightness, 0..1 (the phone's setting when the app hasn't changed it). */
    public static float brightness(Activity a) {
        float b = a.getWindow().getAttributes().screenBrightness;
        if (b >= 0) return b;
        try { return Settings.System.getInt(a.getContentResolver(), Settings.System.SCREEN_BRIGHTNESS) / 255f; } catch (Exception e) { return 0.5f; }
    }

    /** Changes the brightness for Lumen's window only; below 0 = back to the phone's setting. */
    public static void setBrightness(Activity a, float v) {
        a.runOnUiThread(() -> {
            WindowManager.LayoutParams lp = a.getWindow().getAttributes();
            lp.screenBrightness = v < 0 ? WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE : Math.max(0.01f, Math.min(1f, v));
            a.getWindow().setAttributes(lp);
        });
    }

    /** The text on the clipboard ("" if none). */
    public static String clipboard(Activity a) {
        try {
            ClipboardManager cm = (ClipboardManager) a.getSystemService(Context.CLIPBOARD_SERVICE);
            if (cm == null || !cm.hasPrimaryClip()) return "";
            ClipData c = cm.getPrimaryClip();
            if (c == null || c.getItemCount() == 0) return "";
            CharSequence t = c.getItemAt(0).coerceToText(a);
            return t == null ? "" : t.toString();
        } catch (Exception e) { return ""; }
    }

    public static void setClipboard(Activity a, String text) {
        a.runOnUiThread(() -> {
            try {
                ClipboardManager cm = (ClipboardManager) a.getSystemService(Context.CLIPBOARD_SERVICE);
                if (cm != null) cm.setPrimaryClip(ClipData.newPlainText("Lumen", text));
            } catch (Exception ignored) { }
        });
    }

    /** A link shared to Lumen from another app (Share → Lumen, or a magnet link), once. */
    public static String sharedLink(Activity a) {
        try {
            Intent i = a.getIntent();
            if (i == null) return "";
            String out = "";
            if (Intent.ACTION_SEND.equals(i.getAction())) {
                String t = i.getStringExtra(Intent.EXTRA_TEXT);
                if (t != null) out = t;
            } else if (Intent.ACTION_VIEW.equals(i.getAction())) {
                Uri u = i.getData();
                if (u != null) out = u.toString();
            }
            a.setIntent(new Intent(a, a.getClass()));
            return out;
        } catch (Exception e) { return ""; }
    }

    /** Opens a web page in the phone's browser. */
    public static void openUrl(Activity a, String url) {
        a.runOnUiThread(() -> {
            try { a.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url))); } catch (Exception ignored) { }
        });
    }
}
