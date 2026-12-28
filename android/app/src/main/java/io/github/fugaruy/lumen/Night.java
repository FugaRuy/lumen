package io.github.fugaruy.lumen;

import android.app.AlarmManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.os.Build;
import java.util.Calendar;
import org.json.JSONObject;

/**
 * "Movies and shows only at night": Android wakes Lumen up at the hour you chose when something big waits for it. Then
 * KeepAlive runs the Rust engine without a screen until the downloads are done or the night is over (app/src/night.rs).
 */
public class Night extends BroadcastReceiver {
    static final String GO = "io.github.fugaruy.lumen.NIGHT";

    /** Starts the engine when it isn't running yet. */
    static native void begin(String files, String libs, String media);
    /** How it's going (src/card.rs, as JSON), "" = nothing to do, "~" = Lumen is open and looks after it itself. */
    static native String tick(boolean metered, String vpn);
    /** The button of the notification. 0 = the engine isn't running, 1 = Lumen is open, 2 = the engine runs without a screen. */
    static native int press(String what);

    /** The buttons of the notification about downloads: this, and "pause", "resume" or "stop". */
    static final String CARD = "io.github.fugaruy.lumen.CARD.";
    /** Pressed while Lumen was closed: as soon as the engine runs. */
    private static volatile String first;
    private static void pressed(Context c, String what) {
        int there = 0;
        try { System.loadLibrary("lumen_app"); there = press(what); } catch (Throwable e) { android.util.Log.w("Lumen", "the button of the downloads: " + e); }
        android.util.Log.i("Lumen", "downloads: " + what + " with the button" + (there > 0 ? "" : ", while Lumen was closed"));
        KeepAlive.notPaused(c, "resume".equals(what));
        if (there != 1 && "resume".equals(what)) { if (there == 0) first = what; KeepAlive.night(c); } // (somebody has to look after them)
    }

    private static SharedPreferences kept(Context c) { return c.getSharedPreferences("night", Context.MODE_PRIVATE); }

    /** At `hour` (-1 = never), every night until told otherwise. */
    static void set(Context c, int hour) {
        kept(c).edit().putInt("hour", hour).apply();
        AlarmManager am = c.getSystemService(AlarmManager.class);
        PendingIntent pi = PendingIntent.getBroadcast(c, 5, new Intent(c, Night.class).setAction(GO), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        if (am == null) return;
        if (hour < 0) { am.cancel(pi); return; }
        Calendar at = Calendar.getInstance();
        at.set(Calendar.HOUR_OF_DAY, hour); at.set(Calendar.MINUTE, 1); at.set(Calendar.SECOND, 0);
        if (at.getTimeInMillis() <= System.currentTimeMillis()) at.add(Calendar.DAY_OF_YEAR, 1);
        try {
            if (Build.VERSION.SDK_INT < 31 || am.canScheduleExactAlarms()) am.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at.getTimeInMillis(), pi);
            else am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at.getTimeInMillis(), pi);
        } catch (SecurityException e) { am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at.getTimeInMillis(), pi); }
    }

    @Override public void onReceive(Context c, Intent i) {
        String what = i.getAction();
        if (what != null && what.startsWith(CARD)) {
            PendingResult r = goAsync();
            new Thread(() -> { try { pressed(c.getApplicationContext(), what.substring(CARD.length())); } finally { r.finish(); } }, "lumen-button").start();
            return;
        }
        int hour = kept(c).getInt("hour", -1);
        if (hour < 0) return;
        set(c, hour);   // (the next night, and after the phone started again)
        if (GO.equals(i.getAction())) KeepAlive.night(c);
    }

    /** Runs on a thread of its own in KeepAlive. */
    static void work(KeepAlive k) { if (go(k, () -> true)) KeepAlive.stop(k); }

    /** The engine without a screen, until there's nothing to do any more (true), Lumen is open and looks after it itself, or `on` says no. */
    static boolean go(Context k, java.util.function.BooleanSupplier on) {
        try {
            System.loadLibrary("lumen_app");
            java.io.File[] m = k.getExternalMediaDirs();
            begin(k.getFilesDir().getAbsolutePath(), k.getApplicationInfo().nativeLibraryDir, m.length > 0 && m[0] != null ? new java.io.File(m[0], "Lumen").getAbsolutePath() : "");
            if (first != null) { String f = first; first = null; press(f); }
            int quiet = 0;
            while (quiet < 40) {    // two minutes with nothing to do: done
                if (!on.getAsBoolean()) return false;
                String t = tick(Sys.isMetered(k), Sys.vpnOf(k));
                if ("~".equals(t)) return false;
                JSONObject o = t.isEmpty() ? new JSONObject() : new JSONObject(t);
                if (o.has("ready")) Sys.downloaded(k, o.getJSONObject("ready"));
                if (o.optBoolean("paused")) { KeepAlive.paused(k, o); return true; }
                if (o.has("title")) { quiet = 0; Sys.moving(k, o.put("wifi", Loading.wifi(k))); }
                else quiet++;
                Thread.sleep(3000);
            }
            return true;
        } catch (Throwable e) { android.util.Log.w("Lumen", "without a screen: " + e); return true; }
    }
}
