package io.github.fugaruy.lumen;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.webkit.CookieManager;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebStorage;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;

/**
 * Google's own sign-in page for YouTube. The one place in Lumen that shows a web page: Google only lets people sign in
 * there, and nobody should type a Google password into anything else. Lumen doesn't read what's typed or run anything in
 * the page. Once YouTube says you're signed in, its cookies are handed over (Sys.signedIn) and thrown away here, so
 * nothing else uses the same sign-in.
 */
public class SignIn extends Activity {
    /** "" = not finished, "!" = closed without signing in, else YouTube's cookies. Read once. */
    private static volatile String result = "";
    static String take() { String r = result; if (!r.isEmpty()) result = ""; return r; }
    static void begin() { result = ""; }

    /**
     * It's open and not finished. It lives in a task of its own: opening Lumen again from its icon would otherwise close
     * it, for example after getting a code from another app. LumenActivity brings it back to the front.
     */
    private static volatile boolean open;
    static void bringBack(Activity a) {
        if (open) a.startActivity(new android.content.Intent(a, SignIn.class).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK));
    }
    @Override public void finish() { open = false; super.finish(); }

    private static final String START = "https://accounts.google.com/ServiceLogin?service=youtube&uilel=3&passive=true&continue="
        + "https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26hl%3Den%26next%3D%252F";

    private final Handler main = new Handler(Looper.getMainLooper());
    private WebView web;
    private TextView where;
    private ProgressBar bar;
    private boolean done;

    @SuppressLint("SetJavaScriptEnabled")
    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        open = true;
        LinearLayout all = new LinearLayout(this);
        all.setOrientation(LinearLayout.VERTICAL);
        all.setBackgroundColor(getColor(R.color.bg));

        LinearLayout top = new LinearLayout(this);
        top.setGravity(Gravity.CENTER_VERTICAL);
        TextView close = new TextView(this);
        close.setText("✕");
        close.setTextColor(Color.WHITE);
        close.setTextSize(TypedValue.COMPLEX_UNIT_SP, 20);
        close.setGravity(Gravity.CENTER);
        close.setContentDescription("Close");
        close.setOnClickListener(v -> finish());
        top.addView(close, new LinearLayout.LayoutParams(dp(56), dp(56)));
        // The page's real address, so you can see it's Google's.
        where = new TextView(this);
        where.setTextColor(Color.WHITE);
        where.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        where.setSingleLine(true);
        top.addView(where, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        all.addView(top, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(56)));
        bar = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        all.addView(bar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(4)));

        try { web = new WebView(this); } catch (Throwable t) {
            where.setText("This phone's web page viewer (Android System WebView) is switched off");
            setContentView(all);
            return;
        }
        all.addView(web, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        setContentView(all);
        all.setOnApplyWindowInsetsListener((v, in) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                Insets i = in.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
            } else v.setPadding(in.getSystemWindowInsetLeft(), in.getSystemWindowInsetTop(), in.getSystemWindowInsetRight(), in.getSystemWindowInsetBottom());
            return in;
        });
        if (Build.VERSION.SDK_INT >= 33) getOnBackInvokedDispatcher().registerOnBackInvokedCallback(0, this::back);

        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        web.setWebChromeClient(new WebChromeClient() {
            @Override public void onProgressChanged(WebView v, int p) { bar.setProgress(p); bar.setVisibility(p >= 100 ? View.INVISIBLE : View.VISIBLE); }
        });
        web.setWebViewClient(new WebViewClient() {
            @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) { return r.isForMainFrame() && !allowed(r.getUrl()); }
            @Override public void onPageStarted(WebView v, String url, Bitmap icon) { show(url); look(); }
            @Override public void onPageFinished(WebView v, String url) { show(url); look(); }
        });
        // Always a fresh sign-in, so another account can be chosen.
        CookieManager.getInstance().removeAllCookies(ok -> { if (!isFinishing()) web.loadUrl(START); });
        main.postDelayed(watch, 1000);
    }

    /** Only Google's and YouTube's own pages; anything else stays closed. */
    private static boolean allowed(Uri u) {
        String h = u.getHost() == null ? "" : u.getHost();
        return "https".equals(u.getScheme()) && (h.equals("youtube.com") || h.endsWith(".youtube.com") || h.equals("google.com") || h.endsWith(".google.com") || h.matches("(accounts|www|myaccount)\\.google\\.[a-z]{2,3}(\\.[a-z]{2})?"));
    }

    private void show(String url) {
        String h = Uri.parse(url).getHost();
        where.setText(h == null ? "" : (url.startsWith("https:") ? "🔒 " : "") + h);
    }

    /** YouTube sets some of its cookies a moment after its page has opened. */
    private final Runnable watch = new Runnable() {
        @Override public void run() { if (done || isFinishing()) return; look(); main.postDelayed(this, 700); }
    };

    private void look() {
        if (done || web == null) return;
        String c = CookieManager.getInstance().getCookie("https://www.youtube.com");
        if (c == null || !(c.contains("LOGIN_INFO=") && (c.contains("SAPISID=") || c.contains("__Secure-3PAPISID=")))) return;
        done = true;
        result = c;
        finish();
    }

    private void back() { if (web != null && web.canGoBack()) web.goBack(); else finish(); }
    @SuppressWarnings("deprecation") @Override public void onBackPressed() { back(); }

    @Override protected void onDestroy() {
        main.removeCallbacksAndMessages(null);
        if (isFinishing()) {
            open = false;
            if (!done) result = "!";
            // Nothing of the page stays.
            CookieManager.getInstance().removeAllCookies(null);
            WebStorage.getInstance().deleteAllData();
            if (web != null) { web.clearCache(true); web.clearHistory(); web.clearFormData(); }
        }
        if (web != null) { ((ViewGroup) web.getParent()).removeView(web); web.destroy(); web = null; }
        super.onDestroy();
    }

    private int dp(int v) { return Math.round(v * getResources().getDisplayMetrics().density); }
}
