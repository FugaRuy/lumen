package io.github.fugaruy.lumen;

import android.app.Activity;
import android.content.Context;
import android.media.AudioManager;
import android.media.audiofx.AudioEffect;
import android.media.audiofx.DynamicsProcessing;
import android.media.audiofx.EnvironmentalReverb;
import android.media.audiofx.LoudnessEnhancer;
import android.os.Build;
import android.util.Log;

/** What the phone itself can do with Lumen's sound: evening out loud and soft (night sound), and a big room (reverb).
 *  The player library has no such filters. Each player has its own sound number (session), so nothing else is touched. */
final class Sound {
    private static final int[] SESSION = new int[2];
    private static final AudioEffect[] NIGHT = new AudioEffect[2];
    private static final EnvironmentalReverb[] ROOM = new EnvironmentalReverb[2];

    /** The sound number for a player: 0 songs, 1 videos. */
    static synchronized int session(Activity a, int who) {
        if (SESSION[who] == 0) {
            int n = ((AudioManager) a.getSystemService(Context.AUDIO_SERVICE)).generateAudioSessionId();
            if (n > 0) SESSION[who] = n;
        }
        return SESSION[who];
    }

    static synchronized boolean night(Activity a, int who, boolean on) {
        try {
            if (NIGHT[who] != null) { NIGHT[who].release(); NIGHT[who] = null; }
            if (!on) return true;
            int s = session(a, who);
            if (s <= 0) return false;
            if (Build.VERSION.SDK_INT >= 28) {
                DynamicsProcessing.Mbc soft = new DynamicsProcessing.Mbc(true, true, 1);
                // Everything above -40 dB is pressed together four to one, and the whole then made louder.
                soft.setBand(0, new DynamicsProcessing.MbcBand(true, 20000f, 8f, 350f, 4f, -40f, 8f, -75f, 1f, 0f, 16f));
                DynamicsProcessing.Limiter top = new DynamicsProcessing.Limiter(true, true, 0, 1f, 80f, 12f, -3f, 0f);
                DynamicsProcessing d = new DynamicsProcessing(0, s, new DynamicsProcessing.Config.Builder(DynamicsProcessing.VARIANT_FAVOR_TIME_RESOLUTION, 2, false, 0, true, 1, false, 0, true)
                    .setMbcAllChannelsTo(soft).setLimiterAllChannelsTo(top).build());
                NIGHT[who] = d;
                d.setEnabled(true);
                return d.getEnabled();
            }
            LoudnessEnhancer l = new LoudnessEnhancer(s);
            NIGHT[who] = l;
            l.setTargetGain(900);
            l.setEnabled(true);
            return l.getEnabled();
        } catch (Throwable e) { Log.w("Lumen", "night sound: " + e); return false; }
    }

    /** 0 = off, 100 = a cathedral. */
    static synchronized boolean room(Activity a, int who, int level) {
        try {
            if (level <= 0) { if (ROOM[who] != null) { ROOM[who].release(); ROOM[who] = null; } return true; }
            int s = session(a, who);
            if (s <= 0) return false;
            EnvironmentalReverb r = ROOM[who];
            if (r == null) { r = new EnvironmentalReverb(0, s); ROOM[who] = r; }
            r.setRoomLevel((short) (-2600 + 24 * level));
            r.setRoomHFLevel((short) -700);
            r.setDecayTime(1200 + 28 * level);
            r.setDecayHFRatio((short) 620);
            r.setReflectionsLevel((short) -1400);
            r.setReflectionsDelay(18);
            r.setReverbLevel((short) (200 + 4 * level));
            r.setReverbDelay(34);
            r.setDiffusion((short) 1000);
            r.setDensity((short) 1000);
            r.setEnabled(true);
            return r.getEnabled();
        } catch (Throwable e) { Log.w("Lumen", "reverb: " + e); return false; }
    }
}
