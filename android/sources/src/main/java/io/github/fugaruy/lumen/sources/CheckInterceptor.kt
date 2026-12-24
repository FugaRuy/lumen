package io.github.fugaruy.lumen.sources

import okhttp3.Interceptor
import okhttp3.Response
import java.io.IOException

/** The site shows a "verify you're human" page. The person using Lumen can pass it in SiteCheck. */
class CheckNeeded(val url: String, host: String) : IOException("$host wants to check that you're a person")

/** Cloudflare's documented sign of a challenge page. Nothing here solves it: it's handed to the person. */
class CheckInterceptor : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val request = chain.request()
        val response = chain.proceed(request)
        if (response.header("cf-mitigated") != "challenge") return response
        response.close()
        // A page can only be opened with GET; passing the check counts for the whole site.
        val url = if (request.method == "GET") request.url else request.url.newBuilder().encodedPath("/").query(null).fragment(null).build()
        throw CheckNeeded(url.toString(), request.url.host)
    }
}
