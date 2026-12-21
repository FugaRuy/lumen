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
import android.system.Os;
import android.util.Log;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.Map;
import java.util.zip.ZipEntry;

/**
 * Runs Lumen's engine (the same Rust program as on the PC, built for Android) in the background,
 * so downloads, torrents and library checks keep going while you use other apps.
 * Also prepares its tools: Python + yt-dlp + gallery-dl, ffmpeg/ffprobe and QuickJS.
 */
public class LumenService extends Service {
    static final String TAG = "Lumen";
    static final int PORT = 8686;
    static final String ACTION_QUIT = "io.github.fugaruy.lumen.QUIT";
    private static final String CHANNEL = "lumen";

    private volatile boolean stopping = false;
    private volatile Process engine;
    private Thread runner;

    public static void start(Context c) {
        Intent i = new Intent(c, LumenService.class);
        if (Build.VERSION.SDK_INT >= 26) c.startForegroundService(i); else c.startService(i);
    }

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public void onCreate() {
        super.onCreate();
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationChannel ch = new NotificationChannel(CHANNEL, "Lumen running", NotificationManager.IMPORTANCE_LOW);
            ch.setDescription("Keeps downloads going in the background");
            ch.setShowBadge(false);
            nm.createNotificationChannel(ch);
        }
        Notification n = notification("Ready");
        if (Build.VERSION.SDK_INT >= 29) startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        else startForeground(1, n);
        runner = new Thread(this::run, "lumen-engine");
        runner.start();
    }

    private Notification notification(String text) {
        Intent open = new Intent(this, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent pi = PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Intent quit = new Intent(this, LumenService.class).setAction(ACTION_QUIT);
        PendingIntent qi = PendingIntent.getService(this, 1, quit, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Notification.Builder b = Build.VERSION.SDK_INT >= 26 ? new Notification.Builder(this, CHANNEL) : new Notification.Builder(this);
        return b.setSmallIcon(R.drawable.ic_notif)
                .setContentTitle("Lumen")
                .setContentText(text)
                .setContentIntent(pi)
                .setOngoing(true)
                .addAction(new Notification.Action.Builder(null, "Quit", qi).build())
                .build();
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && ACTION_QUIT.equals(intent.getAction())) {
            stopping = true;
            sendBroadcast(new Intent(ACTION_QUIT).setPackage(getPackageName()));
            stopSelf();
            return START_NOT_STICKY;
        }
        return START_STICKY;
    }

    @Override public void onDestroy() {
        stopping = true;
        Process p = engine;
        if (p != null) p.destroy();
        super.onDestroy();
    }

    // ---------------- tools ----------------

    private File nativeDir() { return new File(getApplicationInfo().nativeLibraryDir); }
    private File toolsDir() { return new File(getNoBackupFilesDir(), "tools"); }

    /** Unpack a bundled package (python, ffmpeg) when it's new or changed. */
    private void unpack(String lib, File dest) throws IOException {
        File src = new File(nativeDir(), lib);
        String stamp = src.length() + ":" + src.lastModified();
        File mark = new File(dest, ".stamp");
        if (mark.exists() && stamp.equals(read(mark))) return;
        deleteTree(dest);
        dest.mkdirs();
        java.util.Set<String> links = symlinks(src);
        String root = dest.getCanonicalPath() + File.separator;
        try (java.util.zip.ZipFile z = new java.util.zip.ZipFile(src)) {
            byte[] buf = new byte[1 << 16];
            java.util.Enumeration<? extends ZipEntry> all = z.entries();
            while (all.hasMoreElements()) {
                ZipEntry e = all.nextElement();
                File f = new File(dest, e.getName());
                if (!f.getCanonicalPath().startsWith(root) && !f.getAbsolutePath().startsWith(root)) continue; // no escaping the folder
                if (e.isDirectory()) { f.mkdirs(); continue; }
                f.getParentFile().mkdirs();
                try (InputStream in = z.getInputStream(e)) {
                    if (links.contains(e.getName())) {
                        // A link (libssl.so → libssl.so.3): its content is where it points.
                        String target = new String(readAll(in), java.nio.charset.StandardCharsets.UTF_8);
                        f.delete();
                        try { Os.symlink(target, f.getAbsolutePath()); } catch (Exception ex) { Log.w(TAG, "link " + e.getName(), ex); }
                        continue;
                    }
                    try (OutputStream o = new FileOutputStream(f)) { int n; while ((n = in.read(buf)) > 0) o.write(buf, 0, n); }
                }
            }
        }
        write(mark, stamp);
    }

    /** Names of the entries that are symbolic links (Unix mode in the zip's central directory). */
    static java.util.Set<String> symlinks(File zip) throws IOException {
        java.util.Set<String> out = new java.util.HashSet<>();
        try (java.io.RandomAccessFile f = new java.io.RandomAccessFile(zip, "r")) {
            long len = f.length();
            int tail = (int) Math.min(len, 65_557);
            byte[] t = new byte[tail];
            f.seek(len - tail); f.readFully(t);
            int eocd = -1;
            for (int i = tail - 22; i >= 0; i--) if (le32(t, i) == 0x06054b50) { eocd = i; break; }
            if (eocd < 0) return out;
            int count = le16(t, eocd + 10);
            long cdOff = le32(t, eocd + 16) & 0xffffffffL, cdSize = le32(t, eocd + 12) & 0xffffffffL;
            byte[] cd = new byte[(int) cdSize];
            f.seek(cdOff); f.readFully(cd);
            int p = 0;
            for (int i = 0; i < count && p + 46 <= cd.length; i++) {
                if (le32(cd, p) != 0x02014b50) break;
                int nameLen = le16(cd, p + 28), extra = le16(cd, p + 30), comment = le16(cd, p + 32);
                int ext = le32(cd, p + 38);
                String name = new String(cd, p + 46, nameLen, java.nio.charset.StandardCharsets.UTF_8);
                if (((ext >>> 16) & 0170000) == 0120000) out.add(name);
                p += 46 + nameLen + extra + comment;
            }
        }
        return out;
    }
    private static int le16(byte[] b, int i) { return (b[i] & 0xff) | (b[i + 1] & 0xff) << 8; }
    private static int le32(byte[] b, int i) { return le16(b, i) | le16(b, i + 2) << 16; }
    private static byte[] readAll(InputStream in) throws IOException {
        java.io.ByteArrayOutputStream o = new java.io.ByteArrayOutputStream(); byte[] b = new byte[8192]; int n;
        while ((n = in.read(b)) > 0) o.write(b, 0, n);
        return o.toByteArray();
    }

    /** Copy an asset (yt-dlp, gallery-dl) when this version of the app hasn't yet. */
    private File asset(String name) throws IOException {
        File f = new File(toolsDir(), name);
        File mark = new File(toolsDir(), name + ".stamp");
        String stamp = String.valueOf(appVersion());
        if (f.exists() && mark.exists() && stamp.equals(read(mark))) return f;
        toolsDir().mkdirs();
        try (InputStream in = getAssets().open(name); OutputStream o = new FileOutputStream(f)) {
            byte[] buf = new byte[1 << 16]; int n;
            while ((n = in.read(buf)) > 0) o.write(buf, 0, n);
        }
        write(mark, stamp);
        return f;
    }

    private long appVersion() {
        try { return getPackageManager().getPackageInfo(getPackageName(), 0).getLongVersionCode(); } catch (Exception e) { return 0; }
    }

    /** ffmpeg and ffprobe by their usual names, pointing at the real programs. */
    private File binDir() throws Exception {
        File bin = new File(getFilesDir(), "bin");
        bin.mkdirs();
        String[][] links = { { "ffmpeg", "libffmpeg.so" }, { "ffprobe", "libffprobe.so" } };
        for (String[] l : links) {
            File link = new File(bin, l[0]);
            File target = new File(nativeDir(), l[1]);
            link.delete();
            Os.symlink(target.getAbsolutePath(), link.getAbsolutePath());
        }
        return bin;
    }

    // ---------------- the engine ----------------

    private void run() {
        File tools = toolsDir();
        File py = new File(tools, "python"), ff = new File(tools, "ffmpeg");
        String ytdlp, gdl, bin;
        try {
            setStatus("Getting ready…");
            unpack("libpython.zip.so", py);
            unpack("libffmpeg.zip.so", ff);
            ytdlp = asset("yt-dlp.pyz").getAbsolutePath();
            gdl = asset("gallery-dl.pyz").getAbsolutePath();
            bin = binDir().getAbsolutePath();
        } catch (Exception e) {
            Log.e(TAG, "tools", e);
            setStatus("Couldn't prepare tools: " + e.getMessage());
            return;
        }
        File data = new File(getFilesDir(), "lumen");
        data.mkdirs();
        File media = mediaDir();
        long backoff = 1000;
        while (!stopping) {
            if (alive()) { sleep(3000); continue; } // already running (e.g. after the service restarted)
            try {
                ProcessBuilder pb = new ProcessBuilder(new File(nativeDir(), "liblumen.so").getAbsolutePath());
                Map<String, String> env = pb.environment();
                env.put("LUMEN_DATA", data.getAbsolutePath());
                env.put("LUMEN_PORT", String.valueOf(PORT));
                env.put("LUMEN_HEADLESS", "1");
                env.put("LUMEN_NO_BROWSER", "1");
                env.put("LUMEN_MEDIA_DIR", media.getAbsolutePath());
                env.put("LUMEN_PYTHON", new File(nativeDir(), "libpython.so").getAbsolutePath());
                env.put("LUMEN_YTDLP_ZIP", ytdlp);
                env.put("LUMEN_GALLERYDL_ZIP", gdl);
                env.put("LUMEN_FFMPEG_DIR", bin);
                env.put("LUMEN_QJS", new File(nativeDir(), "libqjs.so").getAbsolutePath());
                env.put("PYTHONHOME", new File(py, "usr").getAbsolutePath());
                env.put("LD_LIBRARY_PATH", new File(py, "usr/lib").getAbsolutePath() + ":" + new File(ff, "usr/lib").getAbsolutePath());
                env.put("SSL_CERT_FILE", new File(py, "usr/etc/tls/cert.pem").getAbsolutePath());
                env.put("HOME", getFilesDir().getAbsolutePath());
                env.put("TMPDIR", getCacheDir().getAbsolutePath());
                env.put("PATH", bin + ":" + System.getenv("PATH"));
                pb.redirectErrorStream(true);
                long started = System.currentTimeMillis();
                Process p = pb.start();
                engine = p;
                setStatus("Running");
                // The engine's messages go to the phone's log ("adb logcat -s Lumen").
                try (BufferedReader r = new BufferedReader(new InputStreamReader(p.getInputStream()))) {
                    String line;
                    while ((line = r.readLine()) != null) Log.i(TAG, line);
                }
                int code = p.waitFor();
                engine = null;
                Log.w(TAG, "engine stopped (" + code + ")");
                if (System.currentTimeMillis() - started > 60_000) backoff = 1000; else backoff = Math.min(backoff * 2, 30_000);
            } catch (Exception e) {
                Log.e(TAG, "engine", e);
                setStatus("Problem: " + e.getMessage());
            }
            if (!stopping) sleep(backoff);
        }
    }

    /** Downloads go where the Files app can see them: Android/media/<app>/Lumen. */
    private File mediaDir() {
        File[] dirs = getExternalMediaDirs();
        File base = dirs != null && dirs.length > 0 && dirs[0] != null ? dirs[0] : getExternalFilesDir(null);
        if (base == null) base = getFilesDir();
        File d = new File(base, "Lumen");
        d.mkdirs();
        return d;
    }

    static boolean alive() {
        try {
            HttpURLConnection c = (HttpURLConnection) new URL("http://127.0.0.1:" + PORT + "/api/whoami").openConnection();
            c.setConnectTimeout(800); c.setReadTimeout(1500);
            return c.getResponseCode() == 200;
        } catch (Exception e) { return false; }
    }

    private void setStatus(String s) {
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (nm != null) nm.notify(1, notification(s));
    }

    private static void sleep(long ms) { try { Thread.sleep(ms); } catch (InterruptedException ignored) { } }

    private static String read(File f) {
        try { return new String(java.nio.file.Files.readAllBytes(f.toPath())).trim(); } catch (Exception e) { return ""; }
    }
    private static void write(File f, String s) throws IOException {
        try (OutputStream o = new FileOutputStream(f)) { o.write(s.getBytes()); }
    }
    private static void deleteTree(File f) {
        File[] kids = f.listFiles();
        if (kids != null) for (File k : kids) { if (k.isDirectory() && !isLink(k)) deleteTree(k); else k.delete(); }
        f.delete();
    }
    private static boolean isLink(File f) {
        try { return java.nio.file.Files.isSymbolicLink(f.toPath()); } catch (Exception e) { return false; }
    }
}
