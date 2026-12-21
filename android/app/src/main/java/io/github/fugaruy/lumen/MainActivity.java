package io.github.fugaruy.lumen;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Activity;
import android.app.DownloadManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.Settings;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.webkit.JavascriptInterface;
import android.webkit.URLUtil;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.Toast;

/** Lumen's screen on the phone: the same interface as on the PC, talking to the engine on this phone. */
public class MainActivity extends Activity {
    static final String BASE = "http://127.0.0.1:" + LumenService.PORT + "/";
    private WebView web;
    private FrameLayout root;
    private View fullView;
    private WebChromeClient.CustomViewCallback fullCallback;
    private ValueCallback<Uri[]> filePick;
    private String pendingHash;
    private boolean loaded;

    private final BroadcastReceiver quit = new BroadcastReceiver() {
        @Override public void onReceive(Context c, Intent i) { finishAndRemoveTask(); }
    };

    @SuppressLint({"SetJavaScriptEnabled", "AddJavascriptInterface"})
    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] { Manifest.permission.POST_NOTIFICATIONS }, 1);
        }
        LumenService.start(this);
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(quit, new IntentFilter(LumenService.ACTION_QUIT), Context.RECEIVER_NOT_EXPORTED);
        else registerReceiver(quit, new IntentFilter(LumenService.ACTION_QUIT));

        root = new FrameLayout(this);
        root.setBackgroundColor(Color.parseColor("#0D1015"));
        web = new WebView(this);
        web.setBackgroundColor(Color.parseColor("#0D1015"));
        root.addView(web, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        setContentView(root);

        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setAllowFileAccess(false);
        s.setSupportZoom(false);
        s.setUserAgentString(s.getUserAgentString() + " LumenAndroid/1");
        web.addJavascriptInterface(new Bridge(), "LumenAndroid");

        web.setWebViewClient(new WebViewClient() {
            @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                Uri u = r.getUrl();
                String h = u.getHost();
                if ("127.0.0.1".equals(h) || "localhost".equals(h)) return false;
                // Everything else (a site, a store page) opens in your browser.
                try { startActivity(new Intent(Intent.ACTION_VIEW, u)); } catch (Exception e) { toast("No app can open that link"); }
                return true;
            }
        });
        web.setWebChromeClient(new WebChromeClient() {
            @Override public void onShowCustomView(View view, CustomViewCallback cb) {
                if (fullView != null) { cb.onCustomViewHidden(); return; }
                fullView = view; fullCallback = cb;
                root.addView(view, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
                immersive(true);
            }
            @Override public void onHideCustomView() { leaveFullscreen(); }
            @Override public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> cb, FileChooserParams p) {
                if (filePick != null) filePick.onReceiveValue(null);
                filePick = cb;
                try { startActivityForResult(p.createIntent(), 2); } catch (Exception e) { filePick = null; return false; }
                return true;
            }
        });
        // "Save to this device": files go to the phone's Downloads folder.
        web.setDownloadListener((url, ua, disposition, mime, length) -> {
            try {
                String name = URLUtil.guessFileName(url, disposition, mime);
                DownloadManager.Request req = new DownloadManager.Request(Uri.parse(url))
                        .setTitle(name)
                        .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                        .setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, "Lumen/" + name);
                ((DownloadManager) getSystemService(DOWNLOAD_SERVICE)).enqueue(req);
                toast("Saving to Downloads/Lumen: " + name);
            } catch (Exception e) { toast("Couldn't save: " + e.getMessage()); }
        });

        web.loadDataWithBaseURL(null, SPLASH, "text/html", "utf-8", null);
        pendingHash = hashFor(getIntent());
        waitForEngine();
    }

    /** Show Lumen as soon as its engine answers (the first start unpacks the tools: a few seconds). */
    private void waitForEngine() {
        new Thread(() -> {
            for (int i = 0; i < 600 && !isFinishing(); i++) {
                if (LumenService.alive()) {
                    runOnUiThread(() -> {
                        loaded = true;
                        web.loadUrl(BASE + (pendingHash != null ? pendingHash : ""));
                        pendingHash = null;
                    });
                    return;
                }
                try { Thread.sleep(500); } catch (InterruptedException ignored) { }
            }
            runOnUiThread(() -> web.loadDataWithBaseURL(null, SPLASH.replace("Starting Lumen…", "Lumen didn't start. Close it from the notification and open it again."), "text/html", "utf-8", null));
        }).start();
    }

    /** A shared link or a magnet link → Lumen's Add page. */
    private static String hashFor(Intent i) {
        if (i == null) return null;
        if (Intent.ACTION_VIEW.equals(i.getAction()) && i.getData() != null && "magnet".equals(i.getData().getScheme())) {
            return "#/add?magnet=" + Uri.encode(i.getData().toString());
        }
        if (Intent.ACTION_SEND.equals(i.getAction())) {
            String t = i.getStringExtra(Intent.EXTRA_TEXT);
            if (t != null) {
                java.util.regex.Matcher m = java.util.regex.Pattern.compile("(https?://\\S+|magnet:\\S+)").matcher(t);
                if (m.find()) {
                    String link = m.group(1);
                    return link.startsWith("magnet:") ? "#/add?magnet=" + Uri.encode(link) : "#/add?url=" + Uri.encode(link);
                }
            }
        }
        return null;
    }

    @Override protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        String h = hashFor(i);
        if (h == null) return;
        if (loaded) web.loadUrl(BASE + h); else pendingHash = h;
    }

    @Override protected void onActivityResult(int req, int res, Intent data) {
        super.onActivityResult(req, res, data);
        if (req == 2 && filePick != null) {
            filePick.onReceiveValue(WebChromeClient.FileChooserParams.parseResult(res, data));
            filePick = null;
        }
    }

    @Override public void onBackPressed() {
        if (fullView != null) { leaveFullscreen(); return; }
        // Let the page close its own panels (player, reader, dialogs) first.
        web.evaluateJavascript("(window.lumenBack && window.lumenBack()) ? 1 : 0", v -> {
            if ("1".equals(v)) return;
            if (web.canGoBack()) web.goBack(); else moveTaskToBack(true); // keep running
        });
    }

    private void leaveFullscreen() {
        if (fullView == null) return;
        root.removeView(fullView);
        fullView = null;
        if (fullCallback != null) fullCallback.onCustomViewHidden();
        fullCallback = null;
        immersive(false);
    }

    private void immersive(boolean on) {
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController c = getWindow().getInsetsController();
            if (c == null) return;
            if (on) { c.hide(WindowInsets.Type.systemBars()); c.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE); }
            else c.show(WindowInsets.Type.systemBars());
        } else {
            getWindow().getDecorView().setSystemUiVisibility(on ? View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY : 0);
        }
    }

    @Override protected void onDestroy() {
        try { unregisterReceiver(quit); } catch (Exception ignored) { }
        web.destroy();
        super.onDestroy();
    }

    private void toast(String s) { Toast.makeText(this, s, Toast.LENGTH_LONG).show(); }

    /** What the page can ask the phone for (window.LumenAndroid). */
    class Bridge {
        @JavascriptInterface public boolean isAndroid() { return true; }

        /** Keep the screen on while a video plays or you read. */
        @JavascriptInterface public void keepScreenOn(boolean on) {
            runOnUiThread(() -> {
                if (on) getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            });
        }

        /** Open a site so you can pass its "are you human?" check (see CheckActivity). */
        @JavascriptInterface public void passCheck(String url) {
            runOnUiThread(() -> startActivity(new Intent(MainActivity.this, CheckActivity.class).putExtra("url", url)));
        }

        /** Whether Lumen may read folders anywhere on the phone (to import your own files). */
        @JavascriptInterface public boolean hasAllFiles() {
            return Build.VERSION.SDK_INT < 30 || Environment.isExternalStorageManager();
        }
        @JavascriptInterface public void askAllFiles() {
            runOnUiThread(() -> {
                try {
                    startActivity(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:" + getPackageName())));
                } catch (Exception e) {
                    startActivity(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
                }
            });
        }
        @JavascriptInterface public String storageRoot() { return Environment.getExternalStorageDirectory().getAbsolutePath(); }

        @JavascriptInterface public void quit() {
            runOnUiThread(() -> {
                startService(new Intent(MainActivity.this, LumenService.class).setAction(LumenService.ACTION_QUIT));
                finishAndRemoveTask();
            });
        }
    }

    private static final String SPLASH = "<!doctype html><meta name=viewport content='width=device-width'><body style='margin:0;background:#0D1015;color:#ddd;font:16px sans-serif;display:grid;place-items:center;height:100vh'>"
            + "<div style='text-align:center'><svg width=72 height=72 viewBox='0 0 64 64'><circle cx=32 cy=32 r=30 fill='#F5B041'/><path d='M26 20v24l18-12z' fill='#0D1015'/></svg>"
            + "<p>Starting Lumen…</p></div>";
}
