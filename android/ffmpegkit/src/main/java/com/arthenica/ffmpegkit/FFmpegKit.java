package com.arthenica.ffmpegkit;

import android.app.Application;
import android.content.Context;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.List;

/** Runs Lumen's own ffmpeg with these arguments and waits for it. */
public final class FFmpegKit {
    private FFmpegKit() { }

    public static FFmpegSession executeWithArguments(String[] arguments) {
        try {
            Context c = app();
            File tools = new File(c.getNoBackupFilesDir(), "tools");
            List<String> all = new ArrayList<>();
            all.add(new File(c.getApplicationInfo().nativeLibraryDir, "libffmpeg.so").getPath());
            all.add("-nostdin"); all.add("-hide_banner");
            for (String a : arguments) all.add(a);
            ProcessBuilder b = new ProcessBuilder(all).redirectErrorStream(true);
            // (as Lumen starts it: app/src/android.rs)
            b.environment().put("LD_LIBRARY_PATH", new File(tools, "python/usr/lib") + ":" + new File(tools, "ffmpeg/usr/lib"));
            b.environment().put("TMPDIR", c.getCacheDir().getPath());
            Process p = b.start();
            p.getOutputStream().close();
            ByteArrayOutputStream said = new ByteArrayOutputStream();
            try (InputStream in = p.getInputStream()) { byte[] x = new byte[8192]; for (int n; (n = in.read(x)) > 0; ) said.write(x, 0, n); }
            return new FFmpegSession(new ReturnCode(p.waitFor()), said.toString("UTF-8"));
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return new FFmpegSession(new ReturnCode(255), "stopped");
        } catch (Exception e) {
            return new FFmpegSession(new ReturnCode(1), String.valueOf(e));
        }
    }

    private static Context app() throws Exception {
        return (Application) Class.forName("android.app.ActivityThread").getMethod("currentApplication").invoke(null);
    }
}
