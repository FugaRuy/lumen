package io.github.fugaruy.lumen;

import android.app.Notification;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.content.res.Resources;
import android.database.DatabaseErrorHandler;
import android.database.sqlite.SQLiteDatabase;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.Icon;
import androidx.core.app.NotificationCompat;
import androidx.core.graphics.drawable.IconCompat;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;

/** Nuvio's own room in Lumen's folder: it finds only its own files, settings and databases there, as if it were installed by itself. (As Aeri's: Room.java
 *  in Lumen.) Its classes are given this when it's built (lumen.init.gradle). */
public class NuvioRoom extends ContextWrapper {
    static final String MAIN = "com.nuvio.app.launcher.AppIconDefault";
    private static String own = "";

    NuvioRoom(Context base) { super(base); }

    /** For its activities and services. */
    public static Context of(Context base) { return base == null || base instanceof NuvioRoom ? base : new NuvioRoom(base); }

    /** In place of PackageManager.getLaunchIntentForPackage: Lumen's name means Lumen, and Nuvio means itself. */
    public static Intent launch(PackageManager p, String app) {
        if (!app.equals(own)) return p.getLaunchIntentForPackage(app);
        return new Intent(Intent.ACTION_MAIN).setClassName(app, MAIN).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
    }
    static void opened(Context c) { own = c.getPackageName(); }

    // ---- pictures by their number: Android itself looks for that in Lumen, where Nuvio's numbers aren't. So the picture itself goes along.
    private static Bitmap picture(Context c, int id) {
        Drawable d = c.getDrawable(id);
        int n = Math.round(48 * c.getResources().getDisplayMetrics().density);
        Bitmap b = Bitmap.createBitmap(n, n, Bitmap.Config.ARGB_8888);
        d.setBounds(0, 0, n, n); d.draw(new Canvas(b));
        return b;
    }
    /** In place of NotificationCompat.Builder.setSmallIcon. */
    public static NotificationCompat.Builder icon(NotificationCompat.Builder b, int id) { return b.setSmallIcon(IconCompat.createWithBitmap(picture(NuvioApp.one, id))); }
    public static Notification.Builder icon(Notification.Builder b, int id) { return b.setSmallIcon(Icon.createWithBitmap(picture(NuvioApp.one, id))); }
    /** In place of Icon.createWithResource. */
    public static Icon icon(Context c, int id) { return (id >>> 24) == 1 ? Icon.createWithResource(c, id) : Icon.createWithBitmap(picture(c, id)); }

    private static Resources only;
    /** In place of Resources.getIdentifier: a name can be in Lumen too (every app has an "ic_launcher"), so it's looked up in Nuvio's own file. */
    public static int find(Resources r, String name, String kind, String app) {
        try {
            if (only == null) {
                String f = System.getProperty("lumen.nuvio.apk");
                PackageManager p = NuvioApp.one.getPackageManager();
                ApplicationInfo i = p.getPackageArchiveInfo(f, 0).applicationInfo;
                i.sourceDir = f; i.publicSourceDir = f;
                only = p.getResourcesForApplication(i);
            }
            return only.getIdentifier(name, kind, app);
        } catch (Exception e) { android.util.Log.w("Lumen", "Nuvio: " + name + ": " + e); return r.getIdentifier(name, kind, app); }
    }

    private static File made(File f) { f.mkdirs(); return f; }
    private File room() { return made(new File(getBaseContext().getDataDir(), "nuvio")); }

    @Override public File getDataDir() { return room(); }
    @Override public File getFilesDir() { return made(new File(room(), "files")); }
    @Override public File getNoBackupFilesDir() { return made(new File(room(), "no_backup")); }
    @Override public File getCacheDir() { return made(new File(getBaseContext().getCacheDir(), "nuvio")); }
    @Override public File getCodeCacheDir() { return made(new File(getBaseContext().getCodeCacheDir(), "nuvio")); }
    @Override public File getDir(String name, int mode) { return made(new File(room(), "app_" + name)); }
    @Override public File getFileStreamPath(String name) { return new File(getFilesDir(), name); }
    @Override public FileInputStream openFileInput(String name) throws FileNotFoundException { return new FileInputStream(getFileStreamPath(name)); }
    @Override public FileOutputStream openFileOutput(String name, int mode) throws FileNotFoundException { return new FileOutputStream(getFileStreamPath(name), (mode & MODE_APPEND) != 0); }
    @Override public boolean deleteFile(String name) { return getFileStreamPath(name).delete(); }
    @Override public String[] fileList() { String[] l = getFilesDir().list(); return l == null ? new String[0] : l; }

    @Override public File getDatabasePath(String name) { return name.startsWith("/") ? new File(name) : new File(made(new File(room(), "databases")), name); }
    @Override public SQLiteDatabase openOrCreateDatabase(String name, int mode, SQLiteDatabase.CursorFactory f) { return super.openOrCreateDatabase(getDatabasePath(name).getPath(), mode, f); }
    @Override public SQLiteDatabase openOrCreateDatabase(String name, int mode, SQLiteDatabase.CursorFactory f, DatabaseErrorHandler e) { return super.openOrCreateDatabase(getDatabasePath(name).getPath(), mode, f, e); }
    @Override public boolean deleteDatabase(String name) { return SQLiteDatabase.deleteDatabase(getDatabasePath(name)); }
    @Override public String[] databaseList() { String[] l = made(new File(room(), "databases")).list(); return l == null ? new String[0] : l; }

    // Android keeps settings in one folder for the whole app, whatever is asked here: so they get "nuvio." before their name. One may look in the folder
    // which there are: an empty file in its room says so.
    private File sign(String name) { return new File(made(new File(room(), "shared_prefs")), name + ".xml"); }
    @Override public SharedPreferences getSharedPreferences(String name, int mode) {
        File s = sign(name);
        if (!s.exists()) try { s.createNewFile(); } catch (IOException e) { android.util.Log.w("Lumen", "Nuvio's settings: " + e); }
        return getBaseContext().getSharedPreferences("nuvio." + name, mode);
    }
    @Override public boolean deleteSharedPreferences(String name) { sign(name).delete(); return getBaseContext().deleteSharedPreferences("nuvio." + name); }

    @Override public ApplicationInfo getApplicationInfo() {
        ApplicationInfo i = new ApplicationInfo(super.getApplicationInfo());
        i.dataDir = room().getPath();
        return i;
    }
}
