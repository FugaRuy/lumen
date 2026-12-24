package io.github.fugaruy.lumen.sources;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.os.IBinder;

/** Called by Lumen's own process (app/src/jvm.rs): keeps the process with the sources running while it's needed. */
public final class Link {
    private static Conn conn;

    private static final class Conn implements ServiceConnection {
        @Override public void onServiceConnected(ComponentName n, IBinder b) { }
        // (Android starts it again by itself after a crash, as long as it's bound.)
        @Override public void onServiceDisconnected(ComponentName n) { }
    }

    public static synchronized boolean start(Context c) {
        if (conn != null) return true;
        Conn n = new Conn();
        Context app = c.getApplicationContext();
        boolean ok = app.bindService(new Intent(app, SourcesService.class), n, Context.BIND_AUTO_CREATE);
        if (ok) conn = n; else app.unbindService(n);
        return ok;
    }

    public static synchronized void stop(Context c) {
        if (conn == null) return;
        try { c.getApplicationContext().unbindService(conn); } catch (Exception e) { android.util.Log.w("Lumen", "sources: " + e); }
        conn = null;
    }
}
