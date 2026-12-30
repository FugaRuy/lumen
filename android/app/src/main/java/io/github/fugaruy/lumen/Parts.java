package io.github.fugaruy.lumen;

import android.app.AppComponentFactory;
import android.app.Application;
import android.content.pm.ApplicationInfo;
import android.webkit.WebView;

/** Limusic, Aeri and Nuvio are apps of their own inside Lumen, each in a process of its own. Here each gets the start it's made for, and Lumen's own processes
 *  none of it. (Android 9 and newer; before that they aren't offered: Sys.present.) */
public final class Parts extends AppComponentFactory {
    @Override public ClassLoader instantiateClassLoader(ClassLoader cl, ApplicationInfo i) {
        if (Nuvio.can() && Application.getProcessName().endsWith(":nuvio")) try { return Nuvio.loader(i); } catch (Exception e) { android.util.Log.e("Lumen", "Nuvio's classes: " + e); }
        return super.instantiateClassLoader(cl, i);
    }
    @Override public Application instantiateApplication(ClassLoader cl, String name) throws InstantiationException, IllegalAccessException, ClassNotFoundException {
        String p = Application.getProcessName();
        if (p.endsWith(":music")) return start(cl, "music", "com.simohypers.limusic.LimusicApplication");
        if (p.endsWith(":aeri")) return start(cl, "aeri", "io.github.grapedjuice.ytmrs.YtmApp");
        if (p.endsWith(":nuvio") && Nuvio.can()) return start(cl, "nuvio", "com.nuvio.app.NuvioApplication");
        return super.instantiateApplication(cl, name);
    }
    private Application start(ClassLoader cl, String web, String name) throws InstantiationException, IllegalAccessException, ClassNotFoundException {
        WebView.setDataDirectorySuffix(web); // (their sign-in pages: Android wants a folder for each process that shows one)
        return super.instantiateApplication(cl, name);
    }
}
