package io.github.fugaruy.lumen;

import android.app.Activity;
import android.app.Application;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.ApplicationInfo;
import android.content.res.Resources;
import android.content.res.loader.ResourcesLoader;
import android.content.res.loader.ResourcesProvider;
import android.database.DatabaseErrorHandler;
import android.database.sqlite.SQLiteDatabase;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.util.Log;
import androidx.startup.AppInitializer;
import androidx.startup.Initializer;
import androidx.work.Configuration;
import androidx.work.WorkManager;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.lang.reflect.Method;
import java.util.Arrays;

/** What Nuvio's Application is made from in Lumen (lumen.init.gradle): one that finds its things in Nuvio's room, and its pictures and texts in Nuvio's own
 *  package (nuvio.apk, which Parts.java in Lumen started it from). It also starts what Android starts by itself for an app that's installed. */
public class NuvioApp extends Application {
    static NuvioApp one;
    private NuvioRoom room;
    private ResourcesLoader more;

    @Override protected void attachBaseContext(Context base) {
        super.attachBaseContext(base);
        one = this;
        room = new NuvioRoom(base);
        NuvioRoom.opened(base);
        Thread.currentThread().setContextClassLoader(getClass().getClassLoader());
        String apk = System.getProperty("lumen.nuvio.apk");
        try {
            more = new ResourcesLoader();
            more.addProvider(ResourcesProvider.loadFromApk(ParcelFileDescriptor.open(new File(apk), ParcelFileDescriptor.MODE_READ_ONLY)));
            base.getResources().addLoaders(more);
            // For its windows, which Android makes later: it looks here for packages that belong to the app.
            ApplicationInfo i = base.getApplicationInfo();
            String[] l = i.sharedLibraryFiles == null ? new String[0] : i.sharedLibraryFiles;
            if (!Arrays.asList(l).contains(apk)) { l = Arrays.copyOf(l, l.length + 1); l[l.length - 1] = apk; i.sharedLibraryFiles = l; }
        } catch (Exception e) { Log.e("Lumen", "Nuvio's pictures and texts: " + e); }
        registerActivityLifecycleCallbacks(new ActivityLifecycleCallbacks() {
            @Override public void onActivityPreCreated(Activity a, Bundle b) {
                if (theme(a.getResources()) == 0) a.getResources().addLoaders(more);
                int t = theme(a.getResources());
                // (Lumen's manifest can't name it)
                if (t != 0 && a.getClass().getName().startsWith("com.nuvio.app") && !a.getClass().getSimpleName().equals("LinkActivity")) a.setTheme(t);
            }
            @Override public void onActivityCreated(Activity a, Bundle b) { }
            @Override public void onActivityStarted(Activity a) { }
            @Override public void onActivityResumed(Activity a) { }
            @Override public void onActivityPaused(Activity a) { }
            @Override public void onActivityStopped(Activity a) { }
            @Override public void onActivitySaveInstanceState(Activity a, Bundle b) { }
            @Override public void onActivityDestroyed(Activity a) { }
        });
    }
    private int theme(Resources r) { int t = NuvioRoom.find(r, "Theme.Nuvio.Splash", "style", getPackageName()); try { r.getResourceName(t); return t; } catch (Resources.NotFoundException e) { return 0; } }

    @Override public void onCreate() {
        // Numbers of its own for its work: Android counts them for the whole app, and Limusic has work too.
        try { WorkManager.initialize(this, new Configuration.Builder().setJobSchedulerJobIdRange(1_500_000_000, 1_600_000_000).build()); } catch (IllegalStateException e) { Log.i("Lumen", "Nuvio's work: " + e); }
        Bundle parts = new Bundle();
        for (String n : System.getProperty("lumen.nuvio.start", "").split(",")) if (!n.isEmpty()) start(n, parts);
        // androidx.startup takes the names of its parts from the manifest, and some only want to be started that way: so it's given them as that would.
        try { Method m = AppInitializer.class.getDeclaredMethod("discoverAndInitialize", Bundle.class); m.setAccessible(true); m.invoke(AppInitializer.getInstance(this), parts); } catch (Exception e) { Log.e("Lumen", "Nuvio's parts: ", e); }
        super.onCreate();
    }
    /** What stands in its manifest as something to start with the app: a content provider, or a part for androidx.startup. */
    private void start(String name, Bundle parts) {
        try {
            Class<?> c = Class.forName(name, true, getClass().getClassLoader());
            if (Initializer.class.isAssignableFrom(c)) { parts.putString(name, getString(androidx.startup.R.string.androidx_startup)); return; }
            android.content.ContentProvider p = (android.content.ContentProvider) c.getDeclaredConstructor().newInstance();
            android.content.pm.ProviderInfo i = new android.content.pm.ProviderInfo();
            i.applicationInfo = getApplicationInfo(); i.packageName = getPackageName(); i.name = name; i.authority = getPackageName() + ".nuvio." + c.getSimpleName();
            p.attachInfo(this, i);
        } catch (Throwable e) { Log.e("Lumen", "Nuvio: " + name + ": " + e); }
    }

    @Override public File getDataDir() { return room.getDataDir(); }
    @Override public File getFilesDir() { return room.getFilesDir(); }
    @Override public File getNoBackupFilesDir() { return room.getNoBackupFilesDir(); }
    @Override public File getCacheDir() { return room.getCacheDir(); }
    @Override public File getCodeCacheDir() { return room.getCodeCacheDir(); }
    @Override public File getDir(String name, int mode) { return room.getDir(name, mode); }
    @Override public File getFileStreamPath(String name) { return room.getFileStreamPath(name); }
    @Override public FileInputStream openFileInput(String name) throws FileNotFoundException { return room.openFileInput(name); }
    @Override public FileOutputStream openFileOutput(String name, int mode) throws FileNotFoundException { return room.openFileOutput(name, mode); }
    @Override public boolean deleteFile(String name) { return room.deleteFile(name); }
    @Override public String[] fileList() { return room.fileList(); }
    @Override public File getDatabasePath(String name) { return room.getDatabasePath(name); }
    @Override public SQLiteDatabase openOrCreateDatabase(String name, int mode, SQLiteDatabase.CursorFactory f) { return room.openOrCreateDatabase(name, mode, f); }
    @Override public SQLiteDatabase openOrCreateDatabase(String name, int mode, SQLiteDatabase.CursorFactory f, DatabaseErrorHandler e) { return room.openOrCreateDatabase(name, mode, f, e); }
    @Override public boolean deleteDatabase(String name) { return room.deleteDatabase(name); }
    @Override public String[] databaseList() { return room.databaseList(); }
    @Override public SharedPreferences getSharedPreferences(String name, int mode) { return room.getSharedPreferences(name, mode); }
    @Override public boolean deleteSharedPreferences(String name) { return room.deleteSharedPreferences(name); }
    @Override public ApplicationInfo getApplicationInfo() { return room == null ? super.getApplicationInfo() : room.getApplicationInfo(); }
}
