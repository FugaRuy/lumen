package io.github.fugaruy.lumen;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.PendingIntent;
import android.app.PictureInPictureParams;
import android.app.RemoteAction;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ActivityInfo;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.Icon;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Message;
import android.util.Log;
import android.util.Rational;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.webkit.PermissionRequest;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.webkit.JavaScriptReplyProxy;
import androidx.webkit.WebViewCompat;
import androidx.webkit.WebViewFeature;

import org.json.JSONObject;

import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Set;

/**
 * Stremio: its own web version, as it is, with the video under it. On a computer Stremio is this same site with a program
 * around it that plays the video; here Lumen is that program (app/src/stremio.rs answers what the site asks). The site is
 * see-through where the video goes.
 *
 * What you sign in with stays in the site's own storage, in a place of its own: Lumen doesn't read it.
 */
public class Stremio extends Activity {
    private static final String SITE = "https://web.stremio.com";
    /** The name the site knows the program around it by (stremio-web, useShell.ts). */
    private static final String HELLO = "(() => { const c = window.chrome || (window.chrome = {}); if (!c.webview) c.webview = window.lumenShell; })()";

    // app/src/stremio.rs
    private static native boolean begin();
    private static native void hear(String text);
    private static native void tell(String what, String more);
    private static native void place(Surface s, int w, int h);
    private static native void end();
    private static native String test();

    private static WeakReference<Stremio> one = new WeakReference<>(null);
    private static final Handler MAIN = new Handler(Looper.getMainLooper());

    private FrameLayout all;
    private WebView web;
    private SurfaceView picture;
    private View trouble;
    private JavaScriptReplyProxy page;
    private boolean ready;
    /** 0 nothing, 1 playing, 2 paused. */
    private int is;
    private boolean full, small;
    private ValueCallback<Uri[]> choosing;
    private MediaSession session;
    private AudioFocusRequest focus;
    private String title = "", who = "";
    private String link;

    /** (Not one that was opened before this and is closing.) */
    private boolean mine() { return ready && one.get() == this; }
    /** The site's address; the phone test has one of its own. */
    private static String site() { String t = test(); return t == null || t.isEmpty() ? SITE : t; }

    @SuppressLint({"SetJavaScriptEnabled", "RequiresFeature"})
    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        Stremio before = one.get();
        if (before != null && before != this && !before.isFinishing()) before.finish();
        one = new WeakReference<>(this);
        all = new FrameLayout(this);
        all.setBackgroundColor(Color.BLACK);
        setContentView(all);
        if (Build.VERSION.SDK_INT >= 30) getWindow().setDecorFitsSystemWindows(false);
        if (Build.VERSION.SDK_INT >= 28) getWindow().getAttributes().layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        getWindow().setStatusBarColor(Color.TRANSPARENT);
        getWindow().setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 33) getOnBackInvokedDispatcher().registerOnBackInvokedCallback(0, this::back);

        // Where mpv draws. Only there while something plays: two layers cost more than one.
        picture = new SurfaceView(this);
        picture.setVisibility(View.GONE);
        picture.getHolder().addCallback(new SurfaceHolder.Callback() {
            @Override public void surfaceCreated(SurfaceHolder h) { }
            @Override public void surfaceChanged(SurfaceHolder h, int f, int w, int hh) { if (mine()) place(h.getSurface(), w, hh); }
            @Override public void surfaceDestroyed(SurfaceHolder h) { if (mine()) place(null, 0, 0); }
        });
        all.addView(picture, new FrameLayout.LayoutParams(-1, -1));
        // (the site's own colour, until it's there)
        View ground = new View(this);
        ground.setBackgroundColor(0xff0c0b11);
        all.addView(ground, new FrameLayout.LayoutParams(-1, -1));
        this.ground = ground;

        try { web = new WebView(this); } catch (Throwable t) { wrong("This phone's web page viewer (Android System WebView) is switched off, and Stremio needs it", null); return; }
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) || !WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
            wrong("Update \"Android System WebView\" in the Play Store first: Stremio needs a newer one", null);
            return;
        }
        // Its own room for what it keeps: signing in to YouTube (SignIn) empties the other one.
        if (WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) WebViewCompat.setProfile(web, "stremio");
        ready = begin();
        if (!ready) { wrong("The player didn't start", this::recreate); return; }

        web.setBackgroundColor(Color.TRANSPARENT);
        web.setOverScrollMode(View.OVER_SCROLL_NEVER);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setSupportMultipleWindows(true);
        s.setTextZoom(100);
        String site = site();
        Set<String> only = Collections.singleton(site);
        WebViewCompat.addWebMessageListener(web, "lumenShell", only, (v, m, from, main, reply) -> {
            if (!main) return;
            page = reply;
            String t = m.getData();
            if (t == null) return;
            if (!ours(t)) hear(t);
        });
        WebViewCompat.addDocumentStartJavaScript(web, HELLO, only);
        web.setWebViewClient(new WebViewClient() {
            @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) { return r.isForMainFrame() && elsewhere(r.getUrl()); }
            @Override public void onPageStarted(WebView v, String u, Bitmap i) { shown = false; }
            @Override public void onPageCommitVisible(WebView v, String u) { shown = true; clear(); }
            @Override public void onReceivedError(WebView v, WebResourceRequest r, WebResourceError e) {
                Log.i("Lumen", "stremio: " + e.getErrorCode() + " " + e.getDescription() + " " + r.getUrl().getHost());
                if (r.isForMainFrame()) wrong("Stremio's site can't be reached. Is there internet?", () -> v.loadUrl(site + "/"));
            }
            // (what draws the page was stopped by Android, or broke: Lumen goes on)
            @Override public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail d) { Log.w("Lumen", "stremio: its page stopped (" + (d.didCrash() ? "it broke" : "memory") + ")"); all.removeView(web); web.destroy(); web = null; quiet(); wrong("Stremio's page stopped", Stremio.this::recreate); return true; }
        });
        web.setWebChromeClient(new WebChromeClient() {
            // A link that wants a window of its own: in your browser.
            @Override public boolean onCreateWindow(WebView v, boolean dialog, boolean tapped, Message m) {
                WebView w = new WebView(Stremio.this);
                w.setWebViewClient(new WebViewClient() {
                    @Override public boolean shouldOverrideUrlLoading(WebView x, WebResourceRequest r) { if (!elsewhere(r.getUrl())) browser(r.getUrl()); MAIN.post(x::destroy); return true; }
                });
                ((WebView.WebViewTransport) m.obj).setWebView(w);
                m.sendToTarget();
                return true;
            }
            @Override public void onPermissionRequest(PermissionRequest r) { r.deny(); }
            // (your own subtitles)
            @Override public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> done, FileChooserParams p) {
                if (choosing != null) choosing.onReceiveValue(null);
                choosing = done;
                try { startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*").addFlags(Intent.FLAG_ACTIVITY_NO_USER_ACTION), 1); } catch (Exception e) { choosing = null; return false; }
                return true;
            }
        });
        web.setDownloadListener((u, agent, how, type, n) -> browser(Uri.parse(u)));
        all.addView(web, new FrameLayout.LayoutParams(-1, -1));
        all.setOnApplyWindowInsetsListener((v, in) -> { inset(in); return in; });
        link = given(getIntent());
        web.loadUrl(site + "/");
    }
    private View ground;
    private boolean shown;

    /** The bars of the phone don't lie over the site; over a video, nothing keeps room. */
    private void inset(WindowInsets in) {
        if (web == null) return;
        if (full || small) { web.setPadding(0, 0, 0, 0); margins(0, 0, 0, 0); return; }
        if (Build.VERSION.SDK_INT >= 30) {
            Insets i = in.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            margins(i.left, i.top, i.right, i.bottom);
        } else margins(in.getSystemWindowInsetLeft(), in.getSystemWindowInsetTop(), in.getSystemWindowInsetRight(), in.getSystemWindowInsetBottom());
    }
    private void margins(int l, int t, int r, int b) {
        FrameLayout.LayoutParams p = (FrameLayout.LayoutParams) web.getLayoutParams();
        if (p.leftMargin == l && p.topMargin == t && p.rightMargin == r && p.bottomMargin == b) return;
        p.setMargins(l, t, r, b);
        web.setLayoutParams(p);
    }

    // ---------------- the page and the player ----------------

    /** From the player (any thread). */
    @SuppressWarnings("unused") static void post(String s) { MAIN.post(() -> { Stremio a = one.get(); if (a != null && a.page != null) try { a.page.postMessage(s); } catch (Exception e) { Log.w("Lumen", "stremio: " + e); } }); }
    @SuppressWarnings("unused") static void now(int i) { MAIN.post(() -> { Stremio a = one.get(); if (a != null) a.playing(i); }); }

    /** What the site asks of the window, not of the player. */
    private boolean ours(String t) {
        if (t.contains("\"mpv-")) return false;
        try {
            JSONObject o = new JSONObject(t);
            if (o.optJSONArray("args") == null) return false;
            String what = o.getJSONArray("args").getString(0);
            JSONObject a = o.getJSONArray("args").optJSONObject(1);
            switch (what) {
                case "app-ready": knows = true; if (link != null) { go(link); link = null; } return true;
                case "win-set-visibility": if (a != null) fullscreen(a.optBoolean("fullscreen"), true); return true;
                case "win-set-pip": if (a != null && a.optBoolean("enabled")) shrink(); return true;
                case "open-external": browser(Uri.parse(o.getJSONArray("args").optString(1))); return true;
                case "media.metadata": if (a != null) { title = a.optString("title"); who = a.optString("artist"); card(); } return true;
                case "media.status": return true; // (the player itself says so)
                case "quit": out(); return true;
                default: return false;
            }
        } catch (Exception e) { return false; }
    }

    private void playing(int i) {
        int was = is;
        is = i;
        MAIN.removeCallbacks(rest);
        if (i == 0) {
            // (the next episode comes a moment after this one stops)
            MAIN.postDelayed(rest, 900);
        } else {
            if (picture.getVisibility() != View.VISIBLE) picture.setVisibility(View.VISIBLE);
            ground.setVisibility(View.GONE);
            if (was == 0 && !small) fullscreen(true, true);
        }
        if (i == 1) { getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON); listen(); } else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        card();
        params();
    }
    private final Runnable rest = () -> { picture.setVisibility(View.GONE); ground.setVisibility(View.VISIBLE); quiet(); if (full) fullscreen(false, true); };

    /** Over the whole screen, on its side; or back. */
    private void fullscreen(boolean on, boolean say) {
        full = on;
        setRequestedOrientation(on ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE : ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED);
        bars();
        if (say) tell("full", on ? "1" : "0");
    }
    @SuppressWarnings("deprecation") private void bars() {
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController c = getWindow().getInsetsController();
            if (c == null) return;
            c.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
            if (full) c.hide(WindowInsets.Type.systemBars()); else c.show(WindowInsets.Type.systemBars());
        } else getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
            | (full ? View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY : 0));
        all.requestApplyInsets();
    }
    @Override public void onWindowFocusChanged(boolean on) { super.onWindowFocusChanged(on); if (on && full) bars(); }

    // ---------------- links ----------------

    /** True: it isn't the site itself, and it's taken care of. */
    private boolean elsewhere(Uri u) {
        String s = u.getScheme() == null ? "" : u.getScheme();
        if (site().equals(s + "://" + u.getAuthority())) return false;
        if (s.equals("stremio") || s.equals("magnet")) { go(u.toString()); return true; }
        browser(u);
        return true;
    }
    private void browser(Uri u) {
        String s = u.getScheme() == null ? "" : u.getScheme();
        if (!s.equals("https") && !s.equals("http") && !s.equals("mailto")) return;
        try { startActivity(new Intent(Intent.ACTION_VIEW, u).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); } catch (Exception e) { Log.w("Lumen", "stremio: no app for that link"); }
    }
    private static String given(Intent i) { String d = i == null ? null : i.getDataString(); return d != null && (d.startsWith("stremio:") || d.startsWith("magnet:")) ? d : null; }
    @Override protected void onNewIntent(Intent i) { super.onNewIntent(i); String l = given(i); if (l != null && ready) { if (knows) go(l); else link = l; } }
    private boolean knows;
    /** A place in Stremio (stremio:///detail/…), an add-on's page (stremio://its.site/manifest.json), or a torrent. The first two as the site's own address:
     *  an older web viewer reads stremio:// differently than the site expects. */
    private void go(String l) {
        if (l.startsWith("stremio:///")) web.loadUrl(site() + "/#" + l.substring("stremio://".length()));
        else if (l.startsWith("stremio://")) web.loadUrl(site() + "/#/addons?addon=" + Uri.encode("https://" + l.substring("stremio://".length())));
        else tell("link", l);
    }

    @Override protected void onActivityResult(int code, int result, Intent d) {
        super.onActivityResult(code, result, d);
        if (code != 1 || choosing == null) return;
        choosing.onReceiveValue(result == RESULT_OK && d != null && d.getData() != null ? new Uri[] { d.getData() } : null);
        choosing = null;
    }

    private void back() { if (web != null && web.canGoBack() && trouble == null) web.goBack(); else out(); }
    /** To Lumen, also when you came here some other way. */
    private void out() { startActivity(new Intent(this, LumenActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); finish(); }
    @SuppressWarnings("deprecation") @Override public void onBackPressed() { back(); }

    // ---------------- sound, the card, the small window ----------------

    private void listen() {
        AudioManager m = (AudioManager) getSystemService(AUDIO_SERVICE);
        if (focus == null) focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build())
            .setOnAudioFocusChangeListener(c -> { if (c == AudioManager.AUDIOFOCUS_LOSS || c == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) tell("pause", ""); }, MAIN).build();
        if (m.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_FAILED) tell("pause", ""); // (a phone call)
        if (!plugged) { plugged = true; hearOf(unplugged, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)); }
    }
    private void quiet() {
        if (focus != null) { ((AudioManager) getSystemService(AUDIO_SERVICE)).abandonAudioFocusRequest(focus); focus = null; }
        if (plugged) { plugged = false; try { unregisterReceiver(unplugged); } catch (Exception ignored) { } }
        if (session != null) { session.release(); session = null; }
        title = ""; who = "";
    }
    private void hearOf(BroadcastReceiver r, IntentFilter f) { if (Build.VERSION.SDK_INT >= 33) registerReceiver(r, f, Context.RECEIVER_NOT_EXPORTED); else registerReceiver(r, f); }
    private boolean plugged;
    /** The headphones went out, or a button of the small window. */
    private final BroadcastReceiver unplugged = new BroadcastReceiver() { @Override public void onReceive(Context c, Intent i) { tell("pause", ""); } };

    /** For headphone buttons and the lock screen. */
    private void card() {
        if (is == 0) return;
        if (session == null) {
            session = new MediaSession(this, "Stremio");
            session.setCallback(new MediaSession.Callback() {
                @Override public void onPlay() { tell("key", "play"); }
                @Override public void onPause() { tell("key", "pause"); }
                @Override public void onSkipToNext() { tell("key", "next-track"); }
                @Override public void onSkipToPrevious() { tell("key", "previous-track"); }
            }, MAIN);
            session.setActive(true);
        }
        session.setMetadata(new MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, title).putString(MediaMetadata.METADATA_KEY_ARTIST, who).build());
        session.setPlaybackState(new PlaybackState.Builder().setActions(PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS)
            .setState(is == 1 ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED, PlaybackState.PLAYBACK_POSITION_UNKNOWN, 1f).build());
    }

    private static final String BUTTON = "io.github.fugaruy.lumen.STREMIO";
    private PictureInPictureParams.Builder how() {
        PictureInPictureParams.Builder p = new PictureInPictureParams.Builder().setAspectRatio(new Rational(16, 9));
        boolean on = is == 1;
        Intent i = new Intent(BUTTON).setPackage(getPackageName()).putExtra("play", !on);
        PendingIntent tap = PendingIntent.getBroadcast(this, on ? 1 : 2, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        ArrayList<RemoteAction> l = new ArrayList<>();
        l.add(new RemoteAction(Icon.createWithResource(this, on ? android.R.drawable.ic_media_pause : android.R.drawable.ic_media_play), on ? "Pause" : "Play", on ? "Pause" : "Play", tap));
        p.setActions(l);
        if (Build.VERSION.SDK_INT >= 31) p.setAutoEnterEnabled(on).setSeamlessResizeEnabled(true);
        return p;
    }
    private void params() { try { setPictureInPictureParams(how().build()); } catch (Exception ignored) { } }
    private void shrink() { if (is != 0) try { enterPictureInPictureMode(how().build()); } catch (Exception e) { Log.i("Lumen", "stremio: no small window: " + e); } }
    @Override protected void onUserLeaveHint() { super.onUserLeaveHint(); if (is == 1 && Build.VERSION.SDK_INT < 31) shrink(); }
    private final BroadcastReceiver button = new BroadcastReceiver() { @Override public void onReceive(Context c, Intent i) { tell(i.getBooleanExtra("play", false) ? "play" : "pause", ""); } };
    @Override public void onPictureInPictureModeChanged(boolean on, Configuration c) {
        super.onPictureInPictureModeChanged(on, c);
        small = on;
        // (only the picture in the small window)
        if (web != null) web.setVisibility(on ? View.INVISIBLE : View.VISIBLE);
        if (on) hearOf(button, new IntentFilter(BUTTON)); else { try { unregisterReceiver(button); } catch (Exception ignored) { } bars(); }
        if (ready) tell("small", on ? "1" : "0");
    }
    @Override protected void onStop() { super.onStop(); if (ready && is == 1) tell("pause", ""); }

    // ---------------- when it doesn't work ----------------

    private void clear() { if (trouble != null) { all.removeView(trouble); trouble = null; } if (web != null) web.setVisibility(View.VISIBLE); }
    private void wrong(String text, Runnable again) {
        clear();
        LinearLayout l = new LinearLayout(this);
        l.setOrientation(LinearLayout.VERTICAL);
        l.setGravity(Gravity.CENTER);
        l.setBackgroundColor(0xff0c0b11);
        l.setPadding(dp(32), 0, dp(32), 0);
        TextView t = new TextView(this);
        t.setText(text); t.setTextColor(Color.WHITE); t.setTextSize(TypedValue.COMPLEX_UNIT_SP, 17); t.setGravity(Gravity.CENTER);
        l.addView(t);
        LinearLayout r = new LinearLayout(this);
        r.setGravity(Gravity.CENTER); r.setPadding(0, dp(24), 0, 0);
        if (again != null) r.addView(pill("Try again", 0xff7b5bf5, () -> { clear(); again.run(); }));
        r.addView(pill("Back to Lumen", 0x33ffffff, this::out));
        l.addView(r);
        trouble = l;
        if (web != null) web.setVisibility(View.INVISIBLE);
        all.addView(l, new FrameLayout.LayoutParams(-1, -1));
    }
    private View pill(String text, int colour, Runnable go) {
        TextView t = new TextView(this);
        t.setText(text); t.setTextColor(Color.WHITE); t.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15); t.setGravity(Gravity.CENTER); t.setPadding(dp(20), 0, dp(20), 0);
        GradientDrawable g = new GradientDrawable(); g.setColor(colour); g.setCornerRadius(dp(24)); t.setBackground(g);
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(48)); p.setMargins(dp(6), 0, dp(6), 0); t.setLayoutParams(p);
        t.setOnClickListener(v -> go.run());
        return t;
    }
    private int dp(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }

    @Override protected void onDestroy() {
        MAIN.removeCallbacks(rest);
        quiet();
        if (small) try { unregisterReceiver(button); } catch (Exception ignored) { }
        if (web != null) { all.removeView(web); web.destroy(); web = null; }
        page = null;
        if (one.get() == this) { one = new WeakReference<>(null); if (ready) end(); }
        ready = false;
        super.onDestroy();
    }
}
