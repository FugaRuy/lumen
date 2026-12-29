package io.github.fugaruy.lumen;

import android.app.Application;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.ApplicationInfo;
import android.database.DatabaseErrorHandler;
import android.database.sqlite.SQLiteDatabase;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;

/** What Aeri's Application is made from in Lumen (android/aeri-in-lumen/room.gradle): one that finds its things in Aeri's room. (Android itself wants the
 *  real thing under an Application, so its base can't be a Room: every question is passed on here.) */
public class RoomApp extends Application {
    private Room room;
    @Override protected void attachBaseContext(Context base) { super.attachBaseContext(base); room = new Room(base); Room.opened(base); }
    @Override public void onCreate() {
        super.onCreate();
        // Its own update can't take the place of the Aeri inside Lumen: new versions come with Lumen. (The switch is still there, in its settings.)
        SharedPreferences p = room.getSharedPreferences("updates", MODE_PRIVATE);
        if (!p.contains("auto")) p.edit().putBoolean("auto", false).commit();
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
