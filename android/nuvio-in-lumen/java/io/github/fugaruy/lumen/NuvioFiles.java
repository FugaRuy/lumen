package io.github.fugaruy.lumen;

import android.content.Context;
import android.content.pm.ProviderInfo;

/** What Nuvio lends to another app (a video for another player): from its own room. Limusic has one of these too, and Android tells them apart by the name of
 *  the class. */
public final class NuvioFiles extends androidx.core.content.FileProvider {
    @Override public void attachInfo(Context c, ProviderInfo i) { super.attachInfo(NuvioRoom.of(c), i); }
}
