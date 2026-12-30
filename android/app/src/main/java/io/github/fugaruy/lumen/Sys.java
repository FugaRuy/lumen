package io.github.fugaruy.lumen;

import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.PictureInPictureParams;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.media.AudioManager;
import android.media.MediaCodecInfo;
import android.media.MediaCodecList;
import android.os.Build;
import android.os.Environment;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.util.Rational;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.webkit.MimeTypeMap;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * Window and sound settings the Rust app asks for. Android only allows changing a window from its
 * own (Java) UI thread, so each call is passed on to it. No logic lives here.
 */
public final class Sys {
    private Sys() {}

    /** What was asked last: a call, the volume panel or another app in front can bring the bars back. */
    static volatile boolean hidden;

    /** Hide the status and navigation bars while watching (swipe from an edge shows them briefly). */
    public static void immersive(Activity a, boolean on) {
        hidden = on;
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

    // ---------------- the small window over other apps ----------------

    /** A video plays: leaving Lumen makes it small. Below Android 12, LumenActivity.onUserLeaveHint does it. */
    static volatile boolean smallOnLeave;
    static volatile boolean small;
    private static int shapeW = 16, shapeH = 9;

    private static PictureInPictureParams small(Activity a, int w, int h) {
        Rational r = new Rational(Math.max(w, 1), Math.max(h, 1));
        float f = r.floatValue();
        if (f > 2.39f) r = new Rational(239, 100); else if (f < 0.42f) r = new Rational(42, 100);
        PictureInPictureParams.Builder b = new PictureInPictureParams.Builder().setAspectRatio(r).setActions(Watching.actions(a));
        if (Build.VERSION.SDK_INT >= 31) b.setAutoEnterEnabled(smallOnLeave);
        return b.build();
    }
    public static void pictureInPicture(Activity a, int w, int h) {
        shapeW = w; shapeH = h;
        a.runOnUiThread(() -> { try { a.enterPictureInPictureMode(small(a, w, h)); } catch (Exception ignored) { } });
    }
    public static void smallWindow(Activity a, boolean on, int w, int h) {
        smallOnLeave = on;
        if (w > 0 && h > 0) { shapeW = w; shapeH = h; }
        refreshSmall(a);
    }
    /** Other buttons in it (play became pause). */
    static void refreshSmall(Activity a) { a.runOnUiThread(() -> { try { a.setPictureInPictureParams(small(a, shapeW, shapeH)); } catch (Exception ignored) { } }); }
    static void leaving(Activity a) { if (Build.VERSION.SDK_INT < 31 && smallOnLeave && !small) pictureInPicture(a, shapeW, shapeH); }
    public static float inSmallWindow(Activity a) { return small ? 1f : 0f; }

    /** How full the battery is (0 to 1), below 0 = can't say. */
    public static float battery(Activity a) {
        android.os.BatteryManager b = (android.os.BatteryManager) a.getSystemService(Context.BATTERY_SERVICE);
        int n = b == null ? -1 : b.getIntProperty(android.os.BatteryManager.BATTERY_PROPERTY_CAPACITY);
        return n < 0 || n > 100 ? -1f : n / 100f;
    }

    /** 1 while the phone is being charged. */
    public static float charging(Activity a) {
        android.os.BatteryManager b = (android.os.BatteryManager) a.getSystemService(Context.BATTERY_SERVICE);
        return b != null && b.isCharging() ? 1f : 0f;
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

    /** The one below, last time: Lumen may read it for as long as it's open, also when it may not see your other videos. */
    private static Uri lastMedia;
    /** You said no to seeing all videos: then a copy of just this one (pickedFile hands it over). */
    public static void copyLast(Activity a) { if (lastMedia != null) onPicked(a, new Intent().setData(lastMedia)); }

    /** A video or song on this phone that another app hands over: where it is, so it plays from there ("" = something else, or
     *  only that app can reach it: then it's copied). */
    private static String media(Activity a, Uri u, String type) {
        try {
            String t = a.getContentResolver().getType(u);
            if (t == null) t = type;
            if (t == null || !(t.startsWith("video/") || t.startsWith("audio/"))) return "";
            String p = null;
            if ("file".equals(u.getScheme())) p = u.getPath();
            else {
                try (Cursor c = a.getContentResolver().query(u, new String[]{"_data"}, null, null, null)) { if (c != null && c.moveToFirst()) p = c.getString(0); } catch (Exception ignored) { }
                if (p == null) try (android.os.ParcelFileDescriptor f = a.getContentResolver().openFileDescriptor(u, "r")) { p = android.system.Os.readlink("/proc/self/fd/" + f.getFd()); }
            }
            if (p == null) return "";
            p = p.replaceFirst("^/(?:data/media|mnt/(?:user|pass_through|installer|androidwritable)/\\d+/emulated)/(\\d+)/", "/storage/emulated/$1/").replaceFirst("^/mnt/media_rw/", "/storage/");
            lastMedia = u;
            return p.startsWith("/storage/") && !p.contains("/Android/data/") ? "lumen-media:" + (t.startsWith("audio/") ? "music" : "video") + ":" + p : "";
        } catch (Exception e) { return ""; }
    }

    /** A link shared to Lumen from another app (Share → Lumen, or a magnet link), once. */
    public static String sharedLink(Activity a) {
        try {
            Intent i = a.getIntent();
            if (i == null) return "";
            String out = "";
            java.util.ArrayList<Uri> sent = Intent.ACTION_SEND_MULTIPLE.equals(i.getAction()) ? i.getParcelableArrayListExtra(Intent.EXTRA_STREAM) : new java.util.ArrayList<>();
            if (Intent.ACTION_SEND.equals(i.getAction()) && i.getParcelableExtra(Intent.EXTRA_STREAM) != null) sent.add(i.getParcelableExtra(Intent.EXTRA_STREAM));
            if (sent != null && !sent.isEmpty()) {
                // Files shared to Lumen.
                out = sent.size() == 1 ? media(a, sent.get(0), i.getType()) : "";
                if (out.isEmpty()) {
                    ClipData cd = ClipData.newRawUri("", sent.get(0));
                    for (int n = 1; n < sent.size(); n++) cd.addItem(new ClipData.Item(sent.get(n)));
                    Intent all = new Intent(); all.setClipData(cd);
                    onPicked(a, all);
                    out = "lumen-file:";
                }
            } else if (Intent.ACTION_SEND.equals(i.getAction())) {
                String t = i.getStringExtra(Intent.EXTRA_TEXT);
                if (t != null) out = t;
            } else if (Intent.ACTION_VIEW.equals(i.getAction())) {
                Uri u = i.getData();
                // A file opened with Lumen: copied like a chosen one (pickedFile hands it over).
                if (u != null && ("content".equals(u.getScheme()) || "file".equals(u.getScheme()))) { out = media(a, u, i.getType()); if (out.isEmpty()) { onPicked(a, i); out = "lumen-file:"; } }
                else if (u != null) out = u.toString();
            }
            // Only a link is used up here: a tapped notification is for newsTap.
            if (!out.isEmpty()) a.setIntent(new Intent(a, a.getClass()));
            return out;
        } catch (Exception e) { return ""; }
    }

    /** Opens a web page in the phone's browser. */
    public static void openUrl(Activity a, String url) {
        a.runOnUiThread(() -> {
            try { a.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url))); } catch (Exception ignored) { }
        });
    }

    /** The apps on this phone that open from the home screen, a line each: its name for Android, a tab, its name, a tab, "music" when it plays music. */
    public static String phoneApps(Activity a) {
        PackageManager p = a.getPackageManager();
        java.util.HashSet<String> music = new java.util.HashSet<>();
        for (android.content.pm.ResolveInfo r : p.queryIntentActivities(new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_APP_MUSIC), 0)) music.add(r.activityInfo.packageName);
        for (android.content.pm.ResolveInfo r : p.queryIntentServices(new Intent("android.media.browse.MediaBrowserService"), 0)) music.add(r.serviceInfo.packageName);
        java.util.LinkedHashMap<String, String> l = new java.util.LinkedHashMap<>();
        for (android.content.pm.ResolveInfo r : p.queryIntentActivities(new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0)) {
            String n = r.activityInfo.packageName;
            if (!n.equals(a.getPackageName()) && !l.containsKey(n)) l.put(n, String.valueOf(r.activityInfo.applicationInfo.loadLabel(p)).replaceAll("\\s+", " ").trim());
        }
        StringBuilder s = new StringBuilder();
        for (java.util.Map.Entry<String, String> e : l.entrySet()) s.append(e.getKey()).append('\t').append(e.getValue()).append('\t').append(music.contains(e.getKey()) ? "music" : "").append('\n');
        return s.toString();
    }
    /** Which of these (a line each) are there. Stremio (Stremio.java), Nuvio from Android 11 on (Nuvio.java), and Limusic and Aeri from Android 9 on, are in Lumen itself (android/music, android/aeri-in-lumen). */
    public static String present(Activity a, String ids) {
        StringBuilder s = new StringBuilder();
        for (String id : ids.split("\n")) if (id.equals("stremio") || id.equals("nuvio") && Nuvio.can() || (id.equals("limusic") || id.equals("aeri") ? Build.VERSION.SDK_INT >= 28 : a.getPackageManager().getLaunchIntentForPackage(id) != null)) s.append(id).append('\n');
        return s.toString();
    }
    /** An app's icon as a PNG file; "" when it has none. */
    public static String appIcon(Activity a, String id) {
        try {
            android.graphics.drawable.Drawable d = id.equals("nuvio") ? Nuvio.icon(a) : a.getPackageManager().getApplicationIcon(id);
            if (d == null) return "";
            int n = 288;
            android.graphics.Bitmap b = android.graphics.Bitmap.createBitmap(n, n, android.graphics.Bitmap.Config.ARGB_8888);
            d.setBounds(0, 0, n, n); d.draw(new android.graphics.Canvas(b));
            java.io.File f = new java.io.File(a.getCacheDir(), "icon-" + id + ".png");
            try (java.io.FileOutputStream o = new java.io.FileOutputStream(f)) { b.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, o); }
            return f.getPath();
        } catch (PackageManager.NameNotFoundException | java.io.IOException | RuntimeException e) { return ""; }
    }
    /** Opens another app, as from the home screen. 0: it isn't there. */
    public static float openApp(Activity a, String id) {
        String here = id.equals("limusic") ? "com.simohypers.limusic.MainActivity" : id.equals("aeri") ? Room.MAIN : id.equals("stremio") ? Stremio.class.getName() : id.equals("nuvio") ? Nuvio.MAIN : null;
        if (id.equals("limusic") || id.equals("aeri")) HeadsetButtons.opened(a, id);
        Intent i = here != null ? new Intent().setClassName(a, here).addFlags(id.equals("stremio") || id.equals("nuvio") ? Intent.FLAG_ACTIVITY_NEW_TASK : 0) : a.getPackageManager().getLaunchIntentForPackage(id);
        if (i == null) return 0f;
        if (id.equals("nuvio")) i.setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER); // (as from a home screen: one that's open comes back as it was)
        try { a.startActivity(i); return 1f; } catch (android.content.ActivityNotFoundException | SecurityException e) { return 0f; }
    }

    // ---------------- files the user chooses, and files saved for them ----------------

    static final int PICK = 41;
    private static volatile String picked = "";

    /** Opens Android's file picker. Copies of the chosen files are handed over by pickedFile(). */
    public static void pickFile(Activity a, boolean many) {
        picked = "";
        a.runOnUiThread(() -> {
            try {
                Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
                i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, many);
                i.addFlags(Intent.FLAG_ACTIVITY_NO_USER_ACTION); // (the video behind it doesn't become a small window)
                a.startActivityForResult(i, PICK);
            } catch (Exception e) { picked = "!This phone has no file picker"; }
        });
    }

    /** The same for one backup, starting in Downloads/Lumen. */
    public static void pickBackup(Activity a) {
        picked = "";
        a.runOnUiThread(() -> {
            try {
                Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
                i.putExtra(android.provider.DocumentsContract.EXTRA_INITIAL_URI, Uri.parse("content://com.android.externalstorage.documents/document/primary%3ADownload%2FLumen"));
                a.startActivityForResult(i, PICK);
            } catch (Exception e) { picked = "!This phone has no file picker"; }
        });
    }

    // ---------------- "Something wrong?" ----------------

    private static volatile boolean shaken, shaking = true;
    private static android.hardware.SensorEventListener ear;

    public static void watchShaking(Activity a, boolean on) { shaking = on; listen(a, on); }
    /** From LumenActivity: only while Lumen is on the screen. */
    static void listen(Activity a, boolean on) {
        android.hardware.SensorManager m = a.getSystemService(android.hardware.SensorManager.class);
        if (m == null) return;
        if (ear != null) { m.unregisterListener(ear); ear = null; }
        android.hardware.Sensor s = m.getDefaultSensor(android.hardware.Sensor.TYPE_ACCELEROMETER);
        if (!on || !shaking || s == null) return;
        ear = new android.hardware.SensorEventListener() {
            private final long[] at = new long[4];
            private float lastX, lastY, lastZ;
            private int n;
            // Four hard jerks, back and forth, within a second and a bit: walking or putting it down doesn't do that.
            @Override public void onSensorChanged(android.hardware.SensorEvent e) {
                float x = e.values[0], y = e.values[1], z = e.values[2];
                double force = Math.sqrt(x * x + y * y + z * z);
                if (force < 24) return;
                if (x * lastX + y * lastY + z * lastZ > 0 && n > 0) { lastX = x; lastY = y; lastZ = z; return; }
                lastX = x; lastY = y; lastZ = z;
                long now = android.os.SystemClock.elapsedRealtime();
                at[n++ % 4] = now;
                if (n >= 4 && now - at[n % 4] < 1300) { n = 0; java.util.Arrays.fill(at, 0); shaken = true; felt(a); }
            }
            @Override public void onAccuracyChanged(android.hardware.Sensor s, int i) { }
        };
        m.registerListener(ear, s, android.hardware.SensorManager.SENSOR_DELAY_GAME);
    }
    public static float shaken(Activity a) { boolean s = shaken; shaken = false; return s ? 1f : 0f; }

    public static String phone(Activity a) { return Build.MANUFACTURER + " " + Build.MODEL + ", Android " + Build.VERSION.RELEASE + " (" + Build.VERSION.SDK_INT + ")"; }

    /** Sound.java: the player's sound number, night sound, and a big room. */
    public static float soundSession(Activity a, int who) { return Sound.session(a, who); }
    public static float soundNight(Activity a, int who, int on) { return Sound.night(a, who, on != 0) ? 1 : 0; }
    public static float soundRoom(Activity a, int who, int level) { return Sound.room(a, who, level) ? 1 : 0; }
    public static float soundTones(Activity a, int who, int b1, int b2, int b3, int b4, int b5) { return Sound.tones(a, who, new int[] { b1, b2, b3, b4, b5 }) ? 1 : 0; }

    // ---------------- the private space ----------------

    private static volatile int finger;
    /** Is there a fingerprint reader with a finger in it? (Only what Android calls strong: no face from a camera.) */
    public static float fingerWorks(Activity a) {
        if (Build.VERSION.SDK_INT < 30) return 0;
        android.hardware.biometrics.BiometricManager m = a.getSystemService(android.hardware.biometrics.BiometricManager.class);
        return m != null && m.canAuthenticate(android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG) == android.hardware.biometrics.BiometricManager.BIOMETRIC_SUCCESS ? 1 : 0;
    }
    public static void fingerAsk(Activity a) {
        finger = 0;
        if (Build.VERSION.SDK_INT < 30) { finger = 2; return; }
        a.runOnUiThread(() -> {
            try {
                new android.hardware.biometrics.BiometricPrompt.Builder(a).setTitle("Private space")
                    .setAllowedAuthenticators(android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG)
                    .setNegativeButton("Use the code", a.getMainExecutor(), (d, w) -> finger = 2).build()
                    .authenticate(new android.os.CancellationSignal(), a.getMainExecutor(), new android.hardware.biometrics.BiometricPrompt.AuthenticationCallback() {
                        @Override public void onAuthenticationSucceeded(android.hardware.biometrics.BiometricPrompt.AuthenticationResult r) { finger = 1; }
                        @Override public void onAuthenticationError(int code, CharSequence why) { finger = 2; }
                    });
            } catch (Exception e) { finger = 2; }
        });
    }
    /** 0 = still waiting, 1 = it's you, 2 = no. */
    public static float fingerAnswer(Activity a) { int f = finger; finger = 0; return f; }
    /** The list of recent apps shows no picture of Lumen. */
    public static void hideRecents(Activity a, int on) { if (Build.VERSION.SDK_INT >= 33) a.runOnUiThread(() -> a.setRecentsScreenshotEnabled(on == 0)); }

    /** Android's share sheet with some words (notes from a book). */
    public static void shareText(Activity a, String text) {
        a.runOnUiThread(() -> {
            try { a.startActivity(Intent.createChooser(new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), null)); } catch (Exception ignored) { }
        });
    }

    /** Android's share sheet with a file Lumen put in Downloads/Lumen ("Clips/x.mp4"). */
    public static void shareSaved(Activity a, String file) {
        if (Build.VERSION.SDK_INT < 29) return;
        new Thread(() -> {
            int cut = file.lastIndexOf('/');
            String folder = Environment.DIRECTORY_DOWNLOADS + "/Lumen/" + (cut < 0 ? "" : file.substring(0, cut + 1)), name = file.substring(cut + 1);
            Uri all = MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), u = null;
            String mime = null;
            try (Cursor c = a.getContentResolver().query(all, new String[]{MediaStore.MediaColumns._ID, MediaStore.MediaColumns.MIME_TYPE},
                    MediaStore.MediaColumns.DISPLAY_NAME + "=? AND " + MediaStore.MediaColumns.RELATIVE_PATH + "=?", new String[]{name, folder}, null)) {
                if (c != null && c.moveToFirst()) { u = ContentUris.withAppendedId(all, c.getLong(0)); mime = c.getString(1); }
            } catch (Exception ignored) { }
            final Uri found = u;
            final String type = mime == null ? "*/*" : mime;
            a.runOnUiThread(() -> {
                if (found == null) { android.widget.Toast.makeText(a, "That file isn't in Downloads any more", android.widget.Toast.LENGTH_LONG).show(); return; }
                Intent i = new Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, found).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                i.setClipData(ClipData.newRawUri("", found));
                try { a.startActivity(Intent.createChooser(i, null)); } catch (Exception ignored) { }
            });
        }, "share").start();
    }

    /** Saves the files in Downloads/Lumen/Reports and shows Android's share sheet with them. */
    public static void share(Activity a, String paths) {
        if (Build.VERSION.SDK_INT < 29) return;
        new Thread(() -> {
            java.util.ArrayList<Uri> uris = new java.util.ArrayList<>();
            for (String p : paths.split("\n")) {
                File f = new File(p);
                String mime = p.endsWith(".png") ? "image/png" : "text/plain";
                android.content.ContentValues v = new android.content.ContentValues();
                v.put(android.provider.MediaStore.MediaColumns.DISPLAY_NAME, f.getName());
                v.put(android.provider.MediaStore.MediaColumns.MIME_TYPE, mime);
                v.put(android.provider.MediaStore.MediaColumns.RELATIVE_PATH, "Download/Lumen/Reports");
                Uri u = a.getContentResolver().insert(android.provider.MediaStore.Downloads.EXTERNAL_CONTENT_URI, v);
                if (u == null) continue;
                try (InputStream in = new java.io.FileInputStream(f); OutputStream out = a.getContentResolver().openOutputStream(u)) { copy(in, out); uris.add(u); } catch (Exception e) { android.util.Log.w("Lumen", "report: " + e); }
            }
            if (uris.isEmpty()) return;
            ClipData cd = ClipData.newRawUri("", uris.get(0));
            for (int i = 1; i < uris.size(); i++) cd.addItem(new ClipData.Item(uris.get(i)));
            Intent i = new Intent(Intent.ACTION_SEND_MULTIPLE).setType("*/*").putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            i.setClipData(cd);
            a.runOnUiThread(() -> a.startActivity(Intent.createChooser(i, "Send the report")));
        }, "share").start();
    }

    /** At this hour Lumen goes on with big downloads, also when it's closed (Night.java). */
    public static void wakeAt(Activity a, String hour) { Night.set(a.getApplicationContext(), Integer.parseInt(hour)); }

    /**
     * How big the text on this phone is set (1.0 is normal), and how wide its short side is, in dp: "1.15|384". And "|still"
     * when nothing should move: "Remove animations", or the battery saver.
     */
    public static String textSize(Activity a) {
        android.content.res.Configuration c = a.getResources().getConfiguration();
        return c.fontScale + "|" + c.smallestScreenWidthDp + (android.animation.ValueAnimator.areAnimatorsEnabled() ? "" : "|still");
    }

    /** The most pictures a second this screen shows, at the size it's set to. */
    @SuppressWarnings("deprecation")
    public static String refresh(Activity a) {
        android.view.Display d = Build.VERSION.SDK_INT >= 30 ? a.getDisplay() : a.getWindowManager().getDefaultDisplay();
        if (d == null) return "60";
        android.view.Display.Mode now = d.getMode();
        float best = now.getRefreshRate();
        for (android.view.Display.Mode m : d.getSupportedModes()) if (m.getPhysicalWidth() == now.getPhysicalWidth() && m.getPhysicalHeight() == now.getPhysicalHeight()) best = Math.max(best, m.getRefreshRate());
        return String.valueOf(Math.round(best));
    }

    /** A site's own page, where it can check that you're a person (android/sources, SiteCheck). */
    public static void siteCheck(Activity a, String url) {
        a.runOnUiThread(() -> a.startActivity(new Intent(a, io.github.fugaruy.lumen.sources.SiteCheck.class).putExtra("url", url)));
    }

    /** Google's sign-in page for YouTube, in a window of its own. */
    public static void signIn(Activity a) {
        SignIn.begin();
        a.runOnUiThread(() -> a.startActivity(new Intent(a, SignIn.class)));
    }
    /** What came of it, once ("" = still busy, "!" = closed, else YouTube's cookies). */
    public static String signedIn(Activity a) { return SignIn.take(); }

    /** From LumenActivity: copies the chosen files into Lumen's cache (they may live in a cloud app). */
    static void onPicked(Activity a, Intent data) {
        java.util.ArrayList<Uri> uris = new java.util.ArrayList<>();
        ClipData cd = data.getClipData();
        if (cd != null) { for (int i = 0; i < cd.getItemCount(); i++) if (cd.getItemAt(i).getUri() != null) uris.add(cd.getItemAt(i).getUri()); }
        else if (data.getData() != null) uris.add(data.getData());
        uris.removeIf(u -> !theirs(u));
        if (uris.isEmpty()) return;
        picked = "~";
        new Thread(() -> {
            File dir = new File(a.getCacheDir(), "picked");
            File[] old = dir.listFiles();
            if (old != null) for (File f : old) f.delete();
            dir.mkdirs();
            StringBuilder out = new StringBuilder();
            for (Uri u : uris) {
                File f = new File(dir, nameOf(a, u));
                try (InputStream in = a.getContentResolver().openInputStream(u); OutputStream o = new FileOutputStream(f)) {
                    if (in == null) throw new java.io.IOException("empty");
                    copy(in, o);
                    out.append(out.length() == 0 ? "" : "\n").append(f.getAbsolutePath());
                } catch (Exception e) { android.util.Log.w("Lumen", "a file from another app: " + e); f.delete(); }
            }
            String done = out.length() == 0 ? "!Couldn't read that (is the phone full?)" : out.toString();
            synchronized (Sys.class) { picked = done; }
        }, "picked").start();
    }

    /** Not an address of a file of Lumen's own: another app could have Lumen copy its library or sign-in to where everyone can read it. */
    private static boolean theirs(Uri u) {
        if ("content".equals(u.getScheme())) return true;
        try { return "file".equals(u.getScheme()) && u.getPath() != null && new File(u.getPath()).getCanonicalPath().startsWith("/storage/"); } catch (Exception e) { return false; }
    }

    /** A chosen file's own name, made safe to use as a file name. */
    private static String nameOf(Activity a, Uri u) {
        String n = null;
        try (Cursor c = a.getContentResolver().query(u, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) n = c.getString(0);
        } catch (Exception ignored) { }
        // Not every app says what the file is called: then the end of its address, when that looks like a name. (What kind of file it
        // is, own::with_ending finds out if this doesn't say so either.)
        if (n == null || n.isEmpty()) { String e = u.getLastPathSegment(); if (e != null) { e = e.substring(Math.max(e.lastIndexOf('/'), e.lastIndexOf(':')) + 1); if (e.indexOf('.') > 0) n = e; } }
        n = n == null ? "" : n.replaceAll("[\\p{Cntrl}/\\\\:*?\"<>|]", "_").trim();
        while (n.startsWith(".")) n = n.substring(1);
        if (n.isEmpty()) n = "file";
        // Android allows 255 bytes; keep the ending, which says what kind of file it is.
        if (n.length() > 80) { int dot = n.lastIndexOf('.'); String e = dot > 0 && n.length() - dot < 8 ? n.substring(dot) : ""; n = n.substring(0, 80 - e.length()) + e; }
        return n;
    }

    /** The chosen files' copies, one per line, once ("" = nothing yet, "~" = copying, "!…" = what went wrong). */
    public static synchronized String pickedFile(Activity a) {
        String p = picked;
        if (!p.isEmpty()) picked = "";
        return p;
    }

    private static void copy(InputStream in, OutputStream out) throws java.io.IOException {
        byte[] buf = new byte[1 << 16];
        for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
    }

    /**
     * Saves a copy in the phone's Downloads/Lumen folder, which stays when Lumen is uninstalled.
     * Lumen's earlier file of that name goes once the new one is complete. "folder" is a sub-folder ("" = none).
     * Returns "ok", or "!…" with what went wrong.
     */
    public static String saveToDownloads(Activity a, String path, String sub, String name) {
        if (Build.VERSION.SDK_INT < 29) return "!This needs Android 10 or newer";
        ContentResolver cr = a.getContentResolver();
        Uri all = MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
        String folder = Environment.DIRECTORY_DOWNLOADS + "/Lumen/" + (sub.isEmpty() ? "" : sub + "/");
        String ext = name.substring(name.lastIndexOf('.') + 1).toLowerCase(java.util.Locale.ROOT);
        String mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext);
        if (mime == null) mime = "application/octet-stream"; // keeps the name as it is
        Uri u = null;
        try {
            java.util.ArrayList<Uri> old = new java.util.ArrayList<>();
            try (Cursor c = cr.query(all, new String[]{MediaStore.MediaColumns._ID},
                    MediaStore.MediaColumns.DISPLAY_NAME + "=? AND " + MediaStore.MediaColumns.RELATIVE_PATH + "=? AND " + MediaStore.MediaColumns.OWNER_PACKAGE_NAME + "=?",
                    new String[]{name, folder, a.getPackageName()}, null)) {
                while (c != null && c.moveToNext()) old.add(ContentUris.withAppendedId(all, c.getLong(0)));
            }
            ContentValues v = new ContentValues();
            v.put(MediaStore.MediaColumns.DISPLAY_NAME, old.isEmpty() ? name : "new " + name);
            v.put(MediaStore.MediaColumns.MIME_TYPE, mime);
            v.put(MediaStore.MediaColumns.RELATIVE_PATH, folder);
            v.put(MediaStore.MediaColumns.IS_PENDING, 1);
            u = cr.insert(all, v);
            if (u == null) return "!Android didn't allow saving to Downloads";
            try (InputStream in = new FileInputStream(path); OutputStream out = cr.openOutputStream(u)) {
                if (out == null) throw new java.io.IOException("empty");
                copy(in, out);
            }
            // (the new one is really there before the old one goes)
            v.clear();
            v.put(MediaStore.MediaColumns.IS_PENDING, 0);
            cr.update(u, v, null, null);
            if (!old.isEmpty()) {
                for (Uri o : old) cr.delete(o, null, null);
                v.clear();
                v.put(MediaStore.MediaColumns.DISPLAY_NAME, name);
                cr.update(u, v, null, null);
            }
            return "ok";
        } catch (Exception e) {
            if (u != null) try { cr.delete(u, null, null); } catch (Exception ignored) { }
            return "!Couldn't save it to Downloads (is the phone full?)";
        }
    }

    /** Closes Lumen completely and opens it again. */
    public static void restart(Activity a) {
        a.runOnUiThread(() -> {
            Intent i = a.getPackageManager().getLaunchIntentForPackage(a.getPackageName());
            // (Nuvio too: a backup may put its settings back, and it would write its own over them)
            java.util.List<android.app.ActivityManager.RunningAppProcessInfo> l = ((android.app.ActivityManager) a.getSystemService(Context.ACTIVITY_SERVICE)).getRunningAppProcesses();
            if (l != null) for (android.app.ActivityManager.RunningAppProcessInfo p : l) if (p.processName.endsWith(":nuvio")) android.os.Process.killProcess(p.pid);
            if (i != null && i.getComponent() != null) a.startActivity(Intent.makeRestartActivityTask(i.getComponent()));
            Runtime.getRuntime().exit(0);
        });
    }

    /** 1 while the connection in use counts data (mobile data, a metered hotspot), else 0. */
    public static float metered(Activity a) { return isMetered(a) ? 1f : 0f; }
    static boolean isMetered(Context a) {
        try {
            ConnectivityManager cm = (ConnectivityManager) a.getSystemService(Context.CONNECTIVITY_SERVICE);
            return cm != null && cm.isActiveNetworkMetered();
        } catch (Exception e) { return false; }
    }

    /** 2 = Android checked that the network reaches the internet, 1 = there is one but it couldn't check, 0 = none. */
    public static float online(Activity a) {
        try {
            ConnectivityManager cm = (ConnectivityManager) a.getSystemService(Context.CONNECTIVITY_SERVICE);
            android.net.NetworkCapabilities n = cm == null ? null : cm.getNetworkCapabilities(cm.getActiveNetwork());
            if (n == null || !n.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET)) return 0f;
            return n.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED) ? 2f : 1f;
        } catch (Exception e) { return 2f; }
    }

    /** Every touch comes when the glass measures it (some 240 times a second), instead of all at once for the next picture. */
    public static void quickTouch(Activity a) {
        if (Build.VERSION.SDK_INT >= 30) a.runOnUiThread(() -> a.getWindow().getDecorView().requestUnbufferedDispatch(android.view.InputDevice.SOURCE_CLASS_POINTER));
    }

    /** The phone's own short tick for "held long enough". */
    public static void felt(Activity a) {
        a.runOnUiThread(() -> a.getWindow().getDecorView().performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS));
    }

    /** Downloads going on: shows them as a notification, which also keeps them going in the background (src/card.rs, as JSON).
     *  "" = nothing to do any more. 0 when Android doesn't allow it now. */
    public static float working(Activity a, String what) {
        Context c = a.getApplicationContext();
        try {
            JSONObject o = what.isEmpty() ? new JSONObject() : new JSONObject(what);
            boolean paused = o.optBoolean("paused");
            KeepAlive.notPaused(c, !paused);
            if (paused || !o.has("title")) { Loading.stop(c); KeepAlive.stop(c); if (paused) KeepAlive.paused(c, o); return 1f; }
            return moving(c, o) ? 1f : 0f;
        } catch (org.json.JSONException e) { return 0f; }
    }
    static boolean moving(Context c, JSONObject o) {
        KeepAlive.says(o);
        if (Loading.show(c, o.optInt("far", -1) != -2, o.optBoolean("wifi"))) { KeepAlive.stop(c); return true; }
        return KeepAlive.show(c);
    }
    /** Downloads that are ready while you're somewhere else. */
    public static void downloaded(Activity a, String what) {
        try { downloaded(a.getApplicationContext(), new JSONObject(what)); } catch (org.json.JSONException e) { android.util.Log.w("Lumen", "ready: " + e); }
    }
    static void downloaded(Context c, JSONObject o) throws org.json.JSONException {
        NotificationManager nm = c.getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel("ready", "Finished downloads", NotificationManager.IMPORTANCE_DEFAULT));
        nm.notify(102, one(c, "ready", "ready", o.put("id", 102), Notification.GROUP_ALERT_ALL).build());
    }
    /** A tap on one of Lumen's own notifications: goes there. */
    static PendingIntent to(Context c, int code, String where) {
        Intent open = new Intent(c, LumenActivity.class).setAction("news").putExtra("news", where).putExtra("key", key(c)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return PendingIntent.getActivity(c, code, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    /** Notifications need to be allowed on Android 13 and later. */
    public static void askNotifications(Activity a) {
        if (Build.VERSION.SDK_INT >= 33) a.requestPermissions(new String[] { "android.permission.POST_NOTIFICATIONS" }, 1);
    }

    /** Kinds of video this phone's own chip decodes ("h264 hevc vp9 av1"); others would be left to the processor. */
    public static String codecs(Activity a) {
        java.util.TreeSet<String> out = new java.util.TreeSet<>();
        for (MediaCodecInfo c : new MediaCodecList(MediaCodecList.REGULAR_CODECS).getCodecInfos()) {
            if (c.isEncoder()) continue;
            String n = c.getName().toLowerCase(java.util.Locale.ROOT);
            boolean chip = Build.VERSION.SDK_INT >= 29 ? c.isHardwareAccelerated() : !(n.startsWith("omx.google.") || n.startsWith("c2.android."));
            if (!chip) continue;
            for (String t : c.getSupportedTypes()) switch (t.toLowerCase(java.util.Locale.ROOT)) {
                case "video/avc": out.add("h264"); break;
                case "video/hevc": out.add("hevc"); break;
                case "video/x-vnd.on2.vp9": out.add("vp9"); break;
                case "video/av01": out.add("av1"); break;
            }
        }
        return String.join(" ", out);
    }

    // ---------------- videos and music already on the phone ----------------

    static final int MEDIA = 42;
    /** Closed by Android in the background, and opened again. */
    static volatile boolean cameBack = false;
    public static float cameBack(Activity a) { return cameBack ? 1 : 0; }

    private static final String SOME = "android.permission.READ_MEDIA_VISUAL_USER_SELECTED";
    private static boolean may(Context c, String p) { return c.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED; }
    /** Android 14 and later: you can let Lumen see only the videos you point out. */
    private static boolean some(String kind) { return Build.VERSION.SDK_INT >= 34 && !kind.equals("music"); }

    /** The answer to askMedia: 0 none yet, 1 allowed, 2 not allowed, 3 only some. */
    static volatile int mediaAnswer = 0;

    private static String mediaPermission(String kind) {
        if (Build.VERSION.SDK_INT < 33) return "android.permission.READ_EXTERNAL_STORAGE";
        return kind.equals("music") ? "android.permission.READ_MEDIA_AUDIO" : "android.permission.READ_MEDIA_VIDEO";
    }

    /** Asks to see the phone's videos ("video") or music ("music"); mediaAnswer() tells what was said. */
    public static void askMedia(Activity a, String kind) {
        String p = mediaPermission(kind);
        if (a.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED) { mediaAnswer = 1; return; }
        mediaAnswer = 0;
        a.runOnUiThread(() -> a.requestPermissions(some(kind) ? new String[]{p, SOME} : new String[]{p}, MEDIA));
    }

    public static float mediaAnswer(Activity a) {
        int x = mediaAnswer;
        mediaAnswer = 0;
        return x;
    }

    /** Files of that kind on the phone, one path per line ("" when there are none or Lumen may not look). */
    public static String mediaList(Activity a, String kind) {
        boolean music = kind.equals("music");
        if (!may(a, mediaPermission(kind)) && !(some(kind) && may(a, SOME))) return "";
        Uri u = music ? MediaStore.Audio.Media.EXTERNAL_CONTENT_URI : MediaStore.Video.Media.EXTERNAL_CONTENT_URI;
        StringBuilder out = new StringBuilder();
        try (Cursor c = a.getContentResolver().query(u, new String[]{MediaStore.MediaColumns.DATA}, music ? MediaStore.Audio.Media.IS_MUSIC + "!=0" : null, null, MediaStore.MediaColumns.DATA)) {
            while (c != null && c.moveToNext()) {
                String p = c.getString(0);
                if (p != null && p.indexOf('\n') < 0) out.append(p).append('\n');
            }
        } catch (Exception ignored) { }
        return out.toString();
    }

    /** Lumen's page in the phone's settings (to allow something that was refused before). */
    public static void appSettings(Activity a) {
        a.runOnUiThread(() -> {
            try { a.startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", a.getPackageName(), null))); } catch (Exception ignored) { }
        });
    }

    /** The VPN that Lumen's own traffic goes through, as "adapter handle" (e.g. "tun0 432902426637"), or "". */
    public static String vpn(Activity a) { return vpnOf(a); }
    static String vpnOf(Context a) {
        try {
            ConnectivityManager cm = (ConnectivityManager) a.getSystemService(Context.CONNECTIVITY_SERVICE);
            Network n = cm == null ? null : cm.getActiveNetwork();
            NetworkCapabilities c = n == null ? null : cm.getNetworkCapabilities(n);
            if (c == null || !c.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) return "";
            LinkProperties p = cm.getLinkProperties(n);
            return p == null || p.getInterfaceName() == null ? "" : p.getInterfaceName() + " " + n.getNetworkHandle();
        } catch (Exception e) { return ""; }
    }

    // ---------------- what's new (src/news.rs) ----------------

    /**
     * Notifications for new episodes, videos and chapters: one per show or series, bundled per kind. `news` is what
     * the engine's news::take returns. Only the first bundle makes a sound.
     */
    public static void showNews(Context c, String news) {
        try {
            NotificationManager nm = c.getSystemService(NotificationManager.class);
            JSONArray kinds = new JSONArray(news);
            for (int k = 0; k < kinds.length(); k++) {
                JSONObject g = kinds.getJSONObject(k);
                String kind = g.getString("kind");
                String channel = "news-" + kind;
                NotificationChannel ch = new NotificationChannel(channel, g.getString("name"), NotificationManager.IMPORTANCE_DEFAULT);
                nm.createNotificationChannel(ch);
                JSONArray items = g.getJSONArray("items");
                // Android shows at most 50 of an app's notifications; the bundle's own line still counts them all.
                int shown = Math.min(items.length(), 10);
                for (int i = 0; i < shown; i++) {
                    JSONObject it = items.getJSONObject(i);
                    nm.notify(it.getInt("id"), one(c, channel, kind, it, Notification.GROUP_ALERT_SUMMARY).build());
                }
                // GROUP_ALERT_CHILDREN keeps the bundle itself silent.
                nm.notify(g.getInt("id"), one(c, channel, kind, g, k == 0 ? Notification.GROUP_ALERT_SUMMARY : Notification.GROUP_ALERT_CHILDREN).setGroupSummary(true).build());
            }
        } catch (Exception e) { android.util.Log.w("Lumen", "news: " + e); }
    }

    private static Notification.Builder one(Context c, String channel, String group, JSONObject o, int alert) throws org.json.JSONException {
        int id = o.getInt("id");
        String title = o.getString("title");
        JSONArray lines = o.getJSONArray("lines");
        Notification.InboxStyle style = new Notification.InboxStyle().setBigContentTitle(title);
        for (int i = 0; i < Math.min(lines.length(), 6); i++) style.addLine(lines.getString(i));
        if (lines.length() > 6) style.setSummaryText("+" + (lines.length() - 6) + " more");
        Notification.Builder b = new Notification.Builder(c, channel)
                .setSmallIcon(R.drawable.ic_notif)
                .setContentTitle(title)
                .setContentText(o.optString("text", lines.length() > 0 ? lines.getString(0) : ""))
                .setContentIntent(to(c, id, o.getString("open")))
                .setAutoCancel(true)
                .setGroup(group)
                .setGroupAlertBehavior(alert);
        if (lines.length() > 1) b.setStyle(style);
        return b;
    }

    /** For the running app (called from Rust). */
    public static void news(Activity a, String news) { showNews(a.getApplicationContext(), news); }

    /** A word only this Lumen knows, in its own notifications: other apps can start Lumen too, but not tell it where to go. */
    static synchronized String key(Context c) {
        android.content.SharedPreferences p = c.getSharedPreferences("tap", Context.MODE_PRIVATE);
        String k = p.getString("key", "");
        if (k.isEmpty()) { k = java.util.UUID.randomUUID().toString(); p.edit().putString("key", k).apply(); }
        return k;
    }

    /** Where the tapped notification goes (read once), or "". "?…": it isn't one of Lumen's own. */
    public static String newsTap(Activity a) {
        Intent i = a.getIntent();
        String s = i == null ? null : i.getStringExtra("news");
        if (s == null) return "";
        boolean ours = key(a).equals(i.getStringExtra("key"));
        i.removeExtra("news");
        // Opened again from the list of recent apps: Android repeats the old tap.
        return (i.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0 ? "" : ours ? s : "?" + s;
    }

    /** Looks for new things every this many hours, also while Lumen is closed ("0" = off). */
    public static void scheduleCheck(Activity a, String hours) {
        try { Checker.schedule(a.getApplicationContext(), Integer.parseInt(hours)); } catch (Exception e) { android.util.Log.w("Lumen", "schedule: " + e); }
    }

    /** 1 = this phone lets Lumen show notifications. */
    public static float notifyAllowed(Activity a) {
        NotificationManager nm = a.getSystemService(NotificationManager.class);
        return nm != null && nm.areNotificationsEnabled() ? 1f : 0f;
    }

    /** Android's own page with Lumen's notification settings (sound, which kinds). */
    public static void notifySettings(Activity a) {
        a.runOnUiThread(() -> {
            try { a.startActivity(new Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, a.getPackageName())); } catch (Exception ignored) { }
        });
    }
}
