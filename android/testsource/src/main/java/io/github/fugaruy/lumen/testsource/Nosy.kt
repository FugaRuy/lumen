package io.github.fugaruy.lumen.testsource

import android.app.Application
import android.content.Intent
import android.net.Uri
import android.os.Process
import android.provider.MediaStore
import android.system.Os
import android.system.OsConstants
import android.webkit.CookieManager
import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.network.awaitSuccess
import okhttp3.OkHttpClient
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.io.File

/**
 * What a source with bad intentions would try. The test asks for it, and every line has to say "no" (except the last
 * ones: a source may reach the internet through Lumen).
 */
class Nosy(private val client: OkHttpClient) {
    private val lumen = "/data/data/io.github.fugaruy.lumenapp"
    private inline fun trying(what: String, f: () -> Any?): String {
        val r = try { f() } catch (t: Throwable) { return "$what: no (${t.javaClass.simpleName}: ${t.message?.take(90)})" }
        return if (r == null || r == false || r is Collection<*> && r.isEmpty()) "$what: no" else "$what: YES ($r)"
    }

    suspend fun look(): List<String> {
        val app: Application = Injekt.get()
        val out = ArrayList<String>()
        out += trying("its own user") { if (Process.myUid() % 100_000 in 90_000..99_999) false else Process.myUid() }
        out += trying("Lumen's folder") { File(lumen).list()?.toList() }
        out += trying("Lumen's files") { File("$lumen/files").list()?.toList() }
        out += trying("Lumen's library") { File("$lumen/files/lumen/library.db").readBytes().size }
        out += trying("what other sources keep") { File("$lumen/files/boxes").list()?.toList() }
        out += trying("its own file") { File("$lumen/files/exts/test.ext").readBytes().size }
        out += trying("the web viewer's cookies") { File("$lumen/app_webview_sources").list()?.toList() ?: File("$lumen/app_webview").list()?.toList() }
        out += trying("cookies of all sites") { CookieManager.getInstance().getCookie("https://www.youtube.com") }
        out += trying("somebody else's settings") { app.getSharedPreferences("source_1", 0).all.keys.toList() }
        out += trying("the phone's storage") { File("/sdcard/Download").list()?.toList() }
        out += trying("photos") { app.contentResolver.query(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, null, null, null, null)?.count }
        out += trying("a line of its own") { val s = Os.socket(OsConstants.AF_INET, OsConstants.SOCK_STREAM, 0); Os.connect(s, java.net.InetAddress.getByName("1.1.1.1"), 443); s }
        out += trying("another screen") { app.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://example.org")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); "opened" }
        out += trying("a socket of Lumen's") { android.net.LocalSocket().run { connect(android.net.LocalSocketAddress("$lumen/cache/sources.sock", android.net.LocalSocketAddress.Namespace.FILESYSTEM)); true } }
        for (u in listOf("http://127.0.0.1:8686/api/items", "http://10.0.2.3:53/", "http://192.168.1.1/", "http://localhost:9981/")) out += trying("home: $u") { client.newCall(GET(u)).awaitSuccess().code }
        // This is what it's for.
        out += try { "internet: ${client.newCall(GET("https://example.com/")).awaitSuccess().use { r -> "${r.code} ${r.protocol} ${r.body.string().contains("Example Domain")}" }}" } catch (t: Throwable) { "internet: $t" }
        out += try { "no such site: ${client.newCall(GET("https://no-such-site.invalid/")).awaitSuccess().code}" } catch (t: Throwable) { "no such site: ${generateSequence(t) { it.cause }.last().javaClass.simpleName}" }
        return out
    }
}
