package io.github.fugaruy.lumen.sources

import android.annotation.SuppressLint
import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.webkit.CookieManager
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import eu.kanade.tachiyomi.network.NetworkHelper
import java.io.File

/**
 * A site's own page, for when it wants to see a person ("verify you're human"), or wants you to sign in on it. You do
 * that yourself; Lumen only keeps the cookies the site gives, for the source that asked for it. Closes by itself once the
 * site lets you through.
 */
class SiteCheck : Activity() {
    private var web: WebView? = null
    private lateinit var where: TextView
    private lateinit var bar: ProgressBar
    private val main = Handler(Looper.getMainLooper())
    private var challenge = false
    private var before: String? = null
    private var start = ""

    private fun dp(v: Int) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()
    private fun clearance() = CookieManager.getInstance().getCookie(start).orEmpty().split(';').map { it.trim() }.firstOrNull { it.startsWith("cf_clearance=") }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        SourcesService.prepare(this)
        start = intent.getStringExtra("url").orEmpty()
        val ink = Color.rgb(0x0d, 0x12, 0x10)
        val all = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setBackgroundColor(ink) }
        val top = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        fun words(t: String, size: Float) = TextView(this).apply { text = t; setTextColor(Color.WHITE); setTextSize(TypedValue.COMPLEX_UNIT_SP, size); gravity = Gravity.CENTER }
        top.addView(words("✕", 20f).apply { contentDescription = "Close"; setOnClickListener { finish() } }, LinearLayout.LayoutParams(dp(56), dp(56)))
        where = words("", 16f).apply { isSingleLine = true; gravity = Gravity.CENTER_VERTICAL }
        top.addView(where, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        top.addView(words("Done", 16f).apply { setPadding(dp(20), 0, dp(20), 0); setOnClickListener { finish() } }, LinearLayout.LayoutParams(WRAP_CONTENT, dp(56)))
        all.addView(top, LinearLayout.LayoutParams(MATCH_PARENT, dp(56)))
        bar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal)
        all.addView(bar, LinearLayout.LayoutParams(MATCH_PARENT, dp(4)))
        val w = try { WebView(this) } catch (_: Throwable) { where.text = "This phone's web page viewer (Android System WebView) is switched off"; setContentView(all); return }
        web = w
        all.addView(w, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        setContentView(all)
        all.setOnApplyWindowInsetsListener { v, i ->
            if (Build.VERSION.SDK_INT >= 30) {
                val x = i.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime()); v.setPadding(x.left, x.top, x.right, x.bottom)
            } else @Suppress("DEPRECATION") v.setPadding(i.systemWindowInsetLeft, i.systemWindowInsetTop, i.systemWindowInsetRight, i.systemWindowInsetBottom)
            i
        }
        if (Build.VERSION.SDK_INT >= 33) onBackInvokedDispatcher.registerOnBackInvokedCallback(0) { back() }
        before = clearance()
        w.settings.apply { javaScriptEnabled = true; domStorageEnabled = true; allowFileAccess = false; allowContentAccess = false; userAgentString = NetworkHelper.userAgent }
        w.webChromeClient = object : WebChromeClient() {
            override fun onProgressChanged(v: WebView, p: Int) { bar.progress = p; bar.visibility = if (p >= 100) View.INVISIBLE else View.VISIBLE }
        }
        w.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(v: WebView, r: WebResourceRequest) = r.url.scheme != "https" && r.url.scheme != "http"
            override fun onReceivedHttpError(v: WebView, r: WebResourceRequest, e: WebResourceResponse) {
                if (r.isForMainFrame && e.responseHeaders.orEmpty().any { it.key.equals("cf-mitigated", true) && it.value == "challenge" }) challenge = true
            }
            override fun onPageStarted(v: WebView, url: String, icon: Bitmap?) { where.text = Uri.parse(url).host.orEmpty() }
            override fun onPageFinished(v: WebView, url: String) { look() }
        }
        if (start.startsWith("http")) w.loadUrl(start) else finish()
        main.postDelayed(object : Runnable { override fun run() { if (!isFinishing) { look(); main.postDelayed(this, 700) } } }, 1000)
    }

    /** Through: the site gave the cookie that says so. */
    private fun look() {
        val now = clearance()
        if (challenge && now != null && now != before) finish()
    }

    private fun back() { val w = web; if (w != null && w.canGoBack()) w.goBack() else finish() }
    @Deprecated("Android 12 and older") override fun onBackPressed() = back()

    override fun finish() {
        CookieManager.getInstance().flush()
        Gate.checked(applicationContext, start)
        // Lumen's own process waits for this file (app/src/jvm.rs, site_checked).
        try { File(cacheDir, "site-checked").writeText(start) } catch (_: Exception) {}
        super.finish()
    }

    override fun onDestroy() { main.removeCallbacksAndMessages(null); web?.destroy(); web = null; super.onDestroy() }
}
