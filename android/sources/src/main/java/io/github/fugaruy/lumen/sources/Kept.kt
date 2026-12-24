package io.github.fugaruy.lumen.sources

import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.Inet4Address
import java.net.InetAddress

/**
 * What Lumen keeps for one source file: its settings, the cookies of its sites, the servers it went to, and the addresses
 * you typed for it. A box gets its own and nobody else's.
 */
class Kept(dir: File, pkg: String) {
    val file = File(dir.apply { mkdirs() }, "$pkg.json")
    private val all: JSONObject = try { JSONObject(file.readText()) } catch (_: Exception) { JSONObject() }
    private var dirty = !file.exists()

    @Synchronized fun save() {
        if (!dirty) return
        try { val t = File(file.path + ".new"); t.writeText(all.toString()); if (t.renameTo(file)) dirty = false } catch (e: Exception) { Log.w("Lumen", "sources: $e") }
    }
    /** What the source itself wants kept ("prefs" or "cookies"). */
    @Synchronized fun put(what: String, json: ByteArray) {
        if (what != "prefs" && what != "cookies") return
        all.put(what, if (what == "prefs") JSONObject(String(json)) else JSONArray(String(json)))
        dirty = true
        save()
    }

    private fun part(k: String): JSONObject = all.optJSONObject(k) ?: JSONObject().also { all.put(k, it) }

    /** It went to this server. */
    @Synchronized fun went(host: String) {
        val h = part("hosts")
        if (h.length() >= 300 && !h.has(host)) return
        h.put(host, (h.optLong(host) + 1)); dirty = true
    }
    @Synchronized fun hosts(): JSONArray { val h = part("hosts"); return JSONArray(h.keys().asSequence().sortedByDescending { h.optLong(it) }.toList()) }
    @Synchronized fun wentTo(host: String) = part("hosts").has(host)

    /** You typed this in one of its settings: an address in it may be a server at home. */
    @Synchronized fun typed(value: String) {
        val m = part("mine")
        for (w in value.split(' ', ',', ';', '\n', '\t').filter { it.isNotBlank() }.take(20)) {
            val host = w.substringAfter("://").substringBefore('/').substringAfterLast('@').let { if (it.startsWith("[")) it.substringAfter('[').substringBefore(']') else if (it.count { c -> c == ':' } == 1) it.substringBefore(':') else it }.lowercase()
            if (host.isNotEmpty() && host.length < 254 && ('.' in host || ':' in host || host == "localhost" || "://" in w)) { m.put(host, true); dirty = true }
        }
        save()
    }
    @Synchronized fun isMine(host: String) = part("mine").has(host.lowercase())

    /** The source ran into a site that wants to see a person first. */
    @Synchronized fun asks(domain: String) { part("asked").put(domain, true); dirty = true; save() }
    @Synchronized fun asked(domain: String) = part("asked").has(domain)
    /** You passed the check of this site's own page for this source: it gets what that page got. */
    @Synchronized fun checked(domain: String, at: Long) { part("checked").put(domain, at); part("asked").remove(domain); dirty = true; save() }
    @Synchronized fun unchecked(domain: String) { part("checked").remove(domain); dirty = true; save() }
    @Synchronized fun checkedAt(domain: String): Long = part("checked").optLong(domain)

    companion object {
        /** An address on this phone or in the home network. A source has nothing to look for there, unless you typed it. */
        fun atHome(a: InetAddress): Boolean {
            if (a.isAnyLocalAddress || a.isLoopbackAddress || a.isLinkLocalAddress || a.isSiteLocalAddress || a.isMulticastAddress) return true
            val b = a.address.map { it.toInt() and 255 }
            return if (a is Inet4Address) b[0] == 0 || b[0] == 100 && b[1] in 64..127 || b[0] >= 240 else b[0] and 0xfe == 0xfc
        }
    }
}
