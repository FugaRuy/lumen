package eu.kanade.tachiyomi.network

import android.content.Context
import android.webkit.WebView
import eu.kanade.tachiyomi.network.interceptor.UncaughtExceptionInterceptor
import eu.kanade.tachiyomi.network.interceptor.UserAgentInterceptor
import io.github.fugaruy.lumen.sources.CheckInterceptor
import okhttp3.Cache
import okhttp3.OkHttpClient
import java.io.File
import java.util.concurrent.TimeUnit

/** (Lumen's own version: the same members as Mihon's, without its app settings.) */
class NetworkHelper(private val context: Context) {

    val cookieJar = AndroidCookieJar()

    val client: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .cookieJar(cookieJar)
            .connectTimeout(30, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .callTimeout(2, TimeUnit.MINUTES)
            .cache(Cache(File(context.cacheDir, "sources_http"), 8L * 1024 * 1024))
            .addInterceptor(UncaughtExceptionInterceptor())
            .addInterceptor(UserAgentInterceptor(::defaultUserAgentProvider))
            // A site that wants to see a person: Lumen shows you its page, it doesn't go around it.
            .addInterceptor(CheckInterceptor())
            .build()
    }

    @Deprecated("The regular client handles Cloudflare by default")
    val cloudflareClient: OkHttpClient get() = client

    fun defaultUserAgentProvider(): String = userAgent

    companion object {
        /** What Chrome on this phone says, with the version of the phone's own web viewer (the site check uses the same). */
        val userAgent: String by lazy {
            val v = try { WebView.getCurrentWebViewPackage()?.versionName?.substringBefore('.')?.toIntOrNull() } catch (_: Throwable) { null }
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${maxOf(v ?: 0, 140)}.0.0.0 Mobile Safari/537.36"
        }
    }
}
