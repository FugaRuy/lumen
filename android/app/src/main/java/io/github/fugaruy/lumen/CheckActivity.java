package io.github.fugaruy.lumen;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.webkit.CookieManager;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Toast;

import org.json.JSONObject;

import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;

/**
 * Opens a manga site so you can pass its "are you human?" check yourself (Cloudflare).
 * When the site hands out its pass (the cf_clearance cookie), Lumen keeps the cookies and
 * this browser's identity for that site, and the screen closes by itself.
 */
public class CheckActivity extends Activity {
    private WebView web;
    private String url;
    private boolean sent;
    private final Handler h = new Handler(Looper.getMainLooper());

    @SuppressLint("SetJavaScriptEnabled")
    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        url = getIntent().getStringExtra("url");
        if (url == null || !url.startsWith("http")) { finish(); return; }
        setTitle("Pass the check");
        web = new WebView(this);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        CookieManager.getInstance().setAcceptCookie(true);
        CookieManager.getInstance().setAcceptThirdPartyCookies(web, true);
        web.setWebViewClient(new WebViewClient());
        setContentView(web);
        web.loadUrl(url);
        Toast.makeText(this, "Pass the check on this page — Lumen continues by itself", Toast.LENGTH_LONG).show();
        h.postDelayed(this::poll, 1500);
    }

    private String cookies() {
        String c = CookieManager.getInstance().getCookie(url);
        return c == null ? "" : c;
    }

    private void poll() {
        if (isFinishing() || sent) return;
        if (cookies().contains("cf_clearance=")) { send(true); return; }
        h.postDelayed(this::poll, 1000);
    }

    @Override public void onBackPressed() {
        if (!sent && !cookies().isEmpty()) send(false); else finish();
    }

    private void send(boolean passed) {
        sent = true;
        String ua = web.getSettings().getUserAgentString();
        String ck = cookies();
        CookieManager.getInstance().flush();
        new Thread(() -> {
            try {
                JSONObject b = new JSONObject().put("url", url).put("cookies", ck).put("ua", ua);
                HttpURLConnection c = (HttpURLConnection) new URL(MainActivity.BASE + "api/manga/check/passed").openConnection();
                c.setRequestMethod("POST");
                c.setDoOutput(true);
                c.setRequestProperty("Content-Type", "application/json");
                try (OutputStream o = c.getOutputStream()) { o.write(b.toString().getBytes(StandardCharsets.UTF_8)); }
                c.getResponseCode();
            } catch (Exception ignored) { }
            runOnUiThread(() -> {
                if (passed) Toast.makeText(this, "Thanks — Lumen can read this site now", Toast.LENGTH_SHORT).show();
                finish();
            });
        }).start();
    }

    @Override protected void onDestroy() {
        h.removeCallbacksAndMessages(null);
        if (web != null) web.destroy();
        super.onDestroy();
    }
}
