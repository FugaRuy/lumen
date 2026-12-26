package io.github.fugaruy.lumen;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.os.Build;
import android.os.SystemClock;

/**
 * Downloads while you use other apps, on Android 14 and later: a "data transfer you started yourself". Unlike KeepAlive it has no
 * 6 hours a day, and while it waits for Wi-Fi nothing runs: Android starts it again when there's Wi-Fi, also when Lumen was
 * closed in the meantime. It can only be asked for while Lumen is on the screen; otherwise KeepAlive does it.
 */
public class Loading extends JobService {
    private static final int JOB = 8, NOTE = 8;
    private static volatile Loading it;
    private static volatile JobParameters now;
    /** When it was asked for (to see that Android really starts it). */
    private static volatile long asked;

    /** Does it wait for Wi-Fi when there is none? */
    static boolean wifi(Context c) { return Build.VERSION.SDK_INT >= 34 && wifi(c.getSystemService(JobScheduler.class).getPendingJob(JOB)); }
    private static boolean wifi(JobInfo j) { return j != null && j.getNetworkType() == JobInfo.NETWORK_TYPE_UNMETERED; }

    /** Starts it, or changes what it says. False: Android doesn't do it, or not yet. `moving`: something is really coming in. */
    static synchronized boolean show(Context c, boolean moving, boolean wifi) {
        if (Build.VERSION.SDK_INT < 34) return false;
        try {
            JobScheduler js = c.getSystemService(JobScheduler.class);
            JobInfo there = js.getPendingJob(JOB);
            if (there != null && wifi(there) == wifi) {
                Loading l = it;
                if (l != null) { l.say(); return true; }
                // Not started though there's something to do: KeepAlive meanwhile.
                return !moving || SystemClock.elapsedRealtime() - asked < 8000;
            }
            JobInfo want = new JobInfo.Builder(JOB, new ComponentName(c, Loading.class))
                    .setUserInitiated(true)
                    .setRequiredNetworkType(wifi ? JobInfo.NETWORK_TYPE_UNMETERED : JobInfo.NETWORK_TYPE_ANY)
                    .build();
            if (js.schedule(want) != JobScheduler.RESULT_SUCCESS) return false;
            asked = SystemClock.elapsedRealtime();
            return true;
        } catch (Exception e) { android.util.Log.w("Lumen", "downloads as a job: " + e); return false; }
    }

    /** Nothing to do any more. */
    static synchronized void stop(Context c) {
        if (Build.VERSION.SDK_INT < 34) return;
        try {
            Loading l = it; JobParameters p = now;
            it = null; now = null;
            if (l != null && p != null) l.jobFinished(p, false);
            else c.getSystemService(JobScheduler.class).cancel(JOB);
        } catch (Exception e) { android.util.Log.w("Lumen", "downloads as a job: " + e); }
    }

    private void say() {
        JobParameters p = now;
        if (Build.VERSION.SDK_INT >= 34 && p != null) setNotification(p, NOTE, KeepAlive.note(this), JobService.JOB_END_NOTIFICATION_POLICY_REMOVE);
    }

    @Override public boolean onStartJob(JobParameters params) {
        KeepAlive.channel(this);
        now = params;
        it = this;
        say();
        // Lumen is open: its own threads look after the downloads, and say when they're done. Closed since: the engine without a screen.
        new Thread(() -> { if (Night.go(this, () -> now == params)) stop(this); }, "lumen-loading").start();
        return true;
    }

    /** The Wi-Fi is gone, or the phone needs a rest: again when it can. */
    @Override public boolean onStopJob(JobParameters params) {
        if (now == params || now != null && now.getJobId() == params.getJobId()) { it = null; now = null; }
        android.util.Log.i("Lumen", "downloads as a job: stopped (" + (Build.VERSION.SDK_INT >= 31 ? params.getStopReason() : 0) + ")");
        return true;
    }
}
