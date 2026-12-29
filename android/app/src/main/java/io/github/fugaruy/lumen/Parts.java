package io.github.fugaruy.lumen;

import android.app.AppComponentFactory;
import android.app.Application;
import android.webkit.WebView;

/** Limusic and Aeri are apps of their own inside Lumen, each in a process of its own. Here each gets the start it's made for, and Lumen's own processes
 *  none of it. (Android 9 and newer; before that they aren't offered: outside.rs.) */
public final class Parts extends AppComponentFactory {
    @Override public Application instantiateApplication(ClassLoader cl, String name) throws InstantiationException, IllegalAccessException, ClassNotFoundException {
        String p = Application.getProcessName();
        if (p.endsWith(":music")) return start(cl, "music", "com.simohypers.limusic.LimusicApplication");
        if (p.endsWith(":aeri")) return start(cl, "aeri", "io.github.grapedjuice.ytmrs.YtmApp");
        return super.instantiateApplication(cl, name);
    }
    private Application start(ClassLoader cl, String web, String name) throws InstantiationException, IllegalAccessException, ClassNotFoundException {
        WebView.setDataDirectorySuffix(web); // (their sign-in pages: Android wants a folder for each process that shows one)
        return super.instantiateApplication(cl, name);
    }
}
