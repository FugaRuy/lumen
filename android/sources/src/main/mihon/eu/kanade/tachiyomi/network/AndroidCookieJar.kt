package eu.kanade.tachiyomi.network

import io.github.fugaruy.lumen.sources.Outside
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.HttpUrl

/** (Lumen's own version: the same members as Mihon's. Each source file has cookies of its own, and sees no others.) */
class AndroidCookieJar : CookieJar {
    override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) = Outside.cookies.put(cookies)
    override fun loadForRequest(url: HttpUrl): List<Cookie> = get(url)
    fun get(url: HttpUrl): List<Cookie> = Outside.cookies.of(url)
    fun remove(url: HttpUrl, cookieNames: List<String>? = null, maxAge: Int = -1): Int = if (maxAge > 0) 0 else Outside.cookies.remove(url, cookieNames)
    fun removeAll() = Outside.cookies.clear()
}
