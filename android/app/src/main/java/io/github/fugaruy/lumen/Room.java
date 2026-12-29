package io.github.fugaruy.lumen;

import android.content.Context;
import android.content.ContextWrapper;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.database.DatabaseErrorHandler;
import android.database.sqlite.SQLiteDatabase;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;

/** Aeri's own room in Lumen's folder: it finds only its own files, settings and databases there, as if it were installed by itself. Its classes are given
 *  this when Lumen is built (android/aeri-in-lumen/room.gradle). */
public class Room extends ContextWrapper {
    static final String MAIN = "io.github.grapedjuice.ytmrs.MainActivity";
    private static String own = "";

    Room(Context base) { super(base); }

    /** For its activities and services. */
    public static Context of(Context base) { return base == null || base instanceof Room ? base : new Room(base); }

    /** In place of PackageManager.getLaunchIntentForPackage: Lumen's name means Lumen, and Aeri means itself. */
    public static Intent launch(PackageManager p, String app) {
        if (!app.equals(own)) return p.getLaunchIntentForPackage(app);
        return new Intent(Intent.ACTION_MAIN).setClassName(app, MAIN).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
    }
    static void opened(Context c) { own = c.getPackageName(); }

    private static File made(File f) { f.mkdirs(); return f; }
    private File room() { return made(new File(getBaseContext().getDataDir(), "aeri")); }

    @Override public File getDataDir() { return room(); }
    @Override public File getFilesDir() { return made(new File(room(), "files")); }
    @Override public File getNoBackupFilesDir() { return made(new File(room(), "no_backup")); }
    @Override public File getCacheDir() { return made(new File(getBaseContext().getCacheDir(), "aeri")); }
    @Override public File getCodeCacheDir() { return made(new File(getBaseContext().getCodeCacheDir(), "aeri")); }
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

    // Android keeps settings in one folder for the whole app, whatever is asked here: so they get "aeri." before their name. Aeri looks in the folder
    // which there are (its backup): an empty file in its room says so.
    private File sign(String name) { return new File(made(new File(room(), "shared_prefs")), name + ".xml"); }
    @Override public SharedPreferences getSharedPreferences(String name, int mode) {
        File s = sign(name);
        if (!s.exists()) try { s.createNewFile(); } catch (IOException e) { android.util.Log.w("Lumen", "Aeri's settings: " + e); }
        return getBaseContext().getSharedPreferences("aeri." + name, mode);
    }
    @Override public boolean deleteSharedPreferences(String name) { sign(name).delete(); return getBaseContext().deleteSharedPreferences("aeri." + name); }

    @Override public ApplicationInfo getApplicationInfo() {
        ApplicationInfo i = new ApplicationInfo(super.getApplicationInfo());
        i.dataDir = room().getPath();
        return i;
    }
}
