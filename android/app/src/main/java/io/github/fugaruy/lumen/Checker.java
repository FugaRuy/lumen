package io.github.fugaruy.lumen;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;

/**
 * Android wakes this up every few hours, also when Lumen is closed. The Rust code looks for new episodes,
 * uploads and chapters (src/news.rs), and what it found becomes notifications.
 */
public class Checker extends JobService {
    private static final int JOB = 7;

    /** Returns what Sys.showNews shows, or "" (app/src/news.rs). */
    private static native String check(String data);

    /** Every `hours` hours, whenever there is internet; 0 = never. Setting the same again keeps the running clock. */
    static void schedule(Context c, int hours) {
        JobScheduler js = c.getSystemService(JobScheduler.class);
        if (js == null) return;
        if (hours <= 0) { js.cancel(JOB); return; }
        long every = hours * 3600_000L;
        JobInfo old = js.getPendingJob(JOB);
        if (old != null && old.getIntervalMillis() == every) return;
        js.schedule(new JobInfo.Builder(JOB, new ComponentName(c, Checker.class))
                .setPeriodic(every)
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setPersisted(true)
                .build());
    }

    @Override public boolean onStartJob(JobParameters params) {
        new Thread(() -> {
            try {
                System.loadLibrary("lumen_app");
                // Manga from a source made for Mihon: its process is needed for this too.
                String[] exts = new java.io.File(getFilesDir(), "lumen/exts").list();
                if (exts != null && exts.length > 0) io.github.fugaruy.lumen.sources.Link.start(this);
                String news = check(getFilesDir().getAbsolutePath() + "/lumen");
                android.util.Log.i("Lumen", "check while closed: " + (news.isEmpty() ? "nothing new" : news.length() + " bytes of news"));
                if (!news.isEmpty()) Sys.showNews(this, news);
            } catch (Throwable e) { android.util.Log.w("Lumen", "check while closed: " + e); }
            jobFinished(params, false);
        }, "lumen-check").start();
        return true;
    }

    /** Android wants it to stop (e.g. the internet is gone): try again later. */
    @Override public boolean onStopJob(JobParameters params) { return true; }
}
