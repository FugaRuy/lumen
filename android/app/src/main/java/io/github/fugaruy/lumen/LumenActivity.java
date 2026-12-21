package io.github.fugaruy.lumen;

import android.app.NativeActivity;
import android.content.Intent;

/**
 * The app's one screen. Everything is drawn by the Rust app inside NativeActivity; this only keeps
 * a link shared to Lumen while it's already open (the Rust side reads it with Sys.sharedLink).
 */
public class LumenActivity extends NativeActivity {
    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
    }
}
