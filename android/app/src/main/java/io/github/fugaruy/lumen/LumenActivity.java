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
    /** Android gives back what it kept when it closed Lumen by itself; after swiping it away there's nothing. */
    @Override
    protected void onCreate(android.os.Bundle kept) {
        Sys.cameBack = kept != null;
        super.onCreate(kept);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
    }

    /** Google's sign-in page is still open: it goes on where it was. */
    @Override
    protected void onResume() {
        super.onResume();
        SignIn.bringBack(this);
        Sys.listen(this, true);
    }

    @Override
    protected void onPause() {
        super.onPause();
        Sys.listen(this, false);
    }

    /** Home or another app while a video plays (Android 12 and later do it by themselves). */
    @Override
    protected void onUserLeaveHint() {
        super.onUserLeaveHint();
        Sys.leaving(this);
    }

    @Override
    public void onPictureInPictureModeChanged(boolean small, android.content.res.Configuration c) {
        super.onPictureInPictureModeChanged(small, c);
        Sys.small = small;
    }

    /** A file was chosen in Android's file picker (Sys.pickFile). */
    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == Sys.PICK && result == RESULT_OK && data != null) Sys.onPicked(this, data);
    }

    /** The answer to "Allow Lumen to see videos / music?" (Sys.askMedia). */
    @Override
    public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);
        if (request != Sys.MEDIA) return;
        int yes = android.content.pm.PackageManager.PERMISSION_GRANTED;
        Sys.mediaAnswer = results.length > 0 && results[0] == yes ? 1 : results.length > 1 && results[1] == yes ? 3 : 2;
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus && Sys.hidden) Sys.immersive(this, true);
        if (!hasFocus) {
            WindowManager.LayoutParams lp = getWindow().getAttributes();
            if (lp.screenBrightness >= 0) {
                lp.screenBrightness = WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE;
                getWindow().setAttributes(lp);
            }
        }
    }
}
