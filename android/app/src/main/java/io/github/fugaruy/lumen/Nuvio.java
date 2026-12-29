package io.github.fugaruy.lumen;

import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.os.Build;
import android.util.Log;
import dalvik.system.PathClassLoader;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.RandomAccessFile;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/** Nuvio in Lumen: its own complete app (android/nuvio-in-lumen), started from its own file in a process of its own. It uses many of the libraries Limusic
 *  has, in other versions, so its classes can't be among Lumen's: here they're looked up in Nuvio's file and nowhere else. */
final class Nuvio {
    static final String MAIN = "com.nuvio.app.launcher.AppIconDefault";
    /** Android 11: from there on an app can have pictures and texts of another file. */
    static boolean can() { return Build.VERSION.SDK_INT >= 30; }

    /** Where its file is: taken out of Lumen once for every version of Lumen. (Android wants code from a file that nobody can write to.) */
    static synchronized File apk(ApplicationInfo i) throws Exception {
        File base = new File(i.sourceDir), all = new File(i.dataDir, "code_cache/nuvio"), to = new File(new File(all, Long.toHexString(base.lastModified()) + "-" + Integer.toHexString(i.sourceDir.hashCode())), "nuvio.apk");
        if (to.exists()) return to;
        to.getParentFile().mkdirs();
        // (Lumen gets it ready ahead of time, and Nuvio itself could ask at the same moment)
        try (RandomAccessFile l = new RandomAccessFile(new File(all, "lock"), "rw")) {
            java.nio.channels.FileLock lock = l.getChannel().lock();
            try {
                if (to.exists()) return to;
                long t = System.currentTimeMillis();
                File part = new File(to.getPath() + ".part");
                try (ZipFile z = new ZipFile(base); InputStream in = z.getInputStream(z.getEntry("assets/nuvio.apk")); FileOutputStream out = new FileOutputStream(part)) {
                    byte[] b = new byte[1 << 18]; int n;
                    while ((n = in.read(b)) > 0) out.write(b, 0, n);
                    out.getFD().sync();
                }
                part.setReadOnly();
                if (!part.renameTo(to)) throw new java.io.IOException("couldn't put it in its place");
                // Those of older versions of Lumen.
                File[] old = all.listFiles();
                if (old != null) for (File f : old) if (f.isDirectory() && !f.equals(to.getParentFile())) { File[] in = f.listFiles(); if (in != null) for (File x : in) x.delete(); f.delete(); }
                Log.i("Lumen", "Nuvio is ready after " + (System.currentTimeMillis() - t) + " ms");
            } finally { lock.release(); }
        }
        return to;
    }
    /** Ahead of time, so opening it doesn't take longer the first time. */
    static void prepare(Context c) { if (!can()) return; ApplicationInfo i = c.getApplicationInfo(); new Thread(() -> { try { apk(i); } catch (Throwable e) { Log.w("Lumen", "Nuvio couldn't be made ready: " + e); } }, "nuvio").start(); }

    /** Its own picture, from its file. (Null while that isn't ready.) */
    static android.graphics.drawable.Drawable icon(Context c) {
        try {
            String f = apk(c.getApplicationInfo()).getPath();
            android.content.pm.PackageInfo p = c.getPackageManager().getPackageArchiveInfo(f, 0);
            if (p == null) return null;
            p.applicationInfo.sourceDir = f; p.applicationInfo.publicSourceDir = f;
            return c.getPackageManager().getApplicationIcon(p.applicationInfo);
        } catch (Exception e) { Log.w("Lumen", "Nuvio's picture: " + e); return null; }
    }

    /** For its process: finds Nuvio's classes, and Android's own. */
    static ClassLoader loader(ApplicationInfo i) throws Exception {
        String apk = apk(i).getPath();
        System.setProperty("lumen.nuvio.apk", apk);
        try (ZipFile z = new ZipFile(i.sourceDir)) {
            ZipEntry e = z.getEntry("assets/nuvio-start.txt");
            if (e != null) try (InputStream in = z.getInputStream(e)) { ByteArrayOutputStream o = new ByteArrayOutputStream(); int c; while ((c = in.read()) >= 0) o.write(c); System.setProperty("lumen.nuvio.start", o.toString("UTF-8").trim().replace('\n', ',')); }
        }
        // (its libraries stay in a zip of their own: some have the same names as Lumen's)
        String libs = i.nativeLibraryDir + "/libnuvio_libs.so!/lib/" + (i.nativeLibraryDir.endsWith("x86_64") ? "x86_64" : "arm64-v8a");
        return new PathClassLoader(apk, libs, Context.class.getClassLoader());
    }
}
