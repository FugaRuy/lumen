package io.github.fugaruy.lumen;

import android.app.NativeActivity;
import android.content.Intent;
import android.view.WindowManager;

/**
 * The app's one screen. Everything is drawn by the Rust app inside NativeActivity; this keeps a
 * link shared to Lumen while it's already open (the Rust side reads it with Sys.sharedLink), and
 * gives the brightness back to the phone whenever something covers Lumen (the control center,
 * a call), so the phone's own brightness slider always works.
 */
public class LumenActivity extends NativeActivity {
    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (!hasFocus) {
            WindowManager.LayoutParams lp = getWindow().getAttributes();
            if (lp.screenBrightness >= 0) {
                lp.screenBrightness = WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE;
                getWindow().setAttributes(lp);
            }
        }
    }
}
