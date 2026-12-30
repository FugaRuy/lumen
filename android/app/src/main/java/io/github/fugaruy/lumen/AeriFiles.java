package io.github.fugaruy.lumen;

import android.content.Context;
import android.content.pm.ProviderInfo;

/** What Aeri lends to the app you share something with (its res/xml/share_paths): from its own room. Limusic has one of these too, and Android tells them apart by
 *  the name of the class. */
public final class AeriFiles extends androidx.core.content.FileProvider {
    @Override public void attachInfo(Context c, ProviderInfo i) { super.attachInfo(Room.of(c), i); }
}
