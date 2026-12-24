package io.github.fugaruy.lumen.sources

import android.app.Application
import android.content.Context
import android.content.SharedPreferences
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Parcel
import android.os.ParcelFileDescriptor
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.system.StructPollfd
import android.util.Log
import eu.kanade.tachiyomi.network.NetworkHelper
import okhttp3.Cookie
import okhttp3.Dns
import okhttp3.HttpUrl
import org.json.JSONArray
import org.json.JSONObject
import java.io.FileDescriptor
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.ConnectException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketAddress
import java.net.SocketException
import java.net.SocketImpl
import java.net.SocketOptions
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.security.MessageDigest
import java.util.WeakHashMap
import java.util.concurrent.Executors
import javax.net.SocketFactory

/**
 * What a box has of the outside: the door to the gate. Lines to servers, the source's own settings and cookies. Nothing
 * else gets in or out.
 */
object Outside {
    private lateinit var door: IBinder
    private val later = Executors.newSingleThreadExecutor { r -> Thread(r, "lumen-keep").apply { isDaemon = true } }
    private val prefs = HashMap<String, Prefs>()
    private var kept = JSONObject()
    lateinit var cookies: Cookies private set

    fun start(door: IBinder, kept: JSONObject, ua: String) {
        this.door = door
        this.kept = kept.optJSONObject("prefs") ?: JSONObject()
        cookies = Cookies(kept.optJSONArray("cookies") ?: JSONArray())
        NetworkHelper.tell(ua)
        // Also for a source that doesn't use the connection it's given: there is no other way out.
        Gate.quietly { Socket.setSocketImplFactory { LineImpl() } }
    }

    /** One question to the gate. */
    private fun <T> ask(code: Int, put: (Parcel) -> Unit, get: (Parcel) -> T): T {
        val d = Parcel.obtain(); val r = Parcel.obtain()
        try { put(d); if (!door.transact(code, d, r, 0)) throw IOException("Lumen didn't answer"); return get(r) } finally { d.recycle(); r.recycle() }
    }

    /** Hands something to Lumen to keep, in pieces a message can hold. */
    private fun keep(what: String, json: String) {
        val b = json.toByteArray()
        val size = 200_000
        val n = maxOf(1, (b.size + size - 1) / size)
        if (n > 40) { Log.w("Lumen", "box: ${b.size} bytes of $what is too much to keep"); return }
        for (i in 0 until n) ask(Talk.KEEP, { it.writeString(what); it.writeInt(i); it.writeInt(n); it.writeByteArray(b.copyOfRange(i * size, minOf(b.size, (i + 1) * size))) }, {})
    }

    // ---------------------------------------------------------------- settings

    /** What sources get as "the app": the same as any, except that settings go through the door. */
    class App(base: Context) : Application() {
        init { attachBaseContext(base) }
        override fun getApplicationContext(): Context = this
        override fun createDeviceProtectedStorageContext(): Context = this
        override fun getSharedPreferences(name: String, mode: Int): SharedPreferences = settings(name)
    }

    fun settings(name: String): SharedPreferences = synchronized(prefs) { prefs.getOrPut(name) { Prefs(kept.optJSONObject(name) ?: JSONObject()) } }

    private var asked = false
    private fun keepSettings(now: Boolean) {
        fun send() {
            synchronized(prefs) { asked = false }
            val all = JSONObject()
            synchronized(prefs) { kept.keys().forEach { all.put(it, kept.get(it)) }; prefs.forEach { (k, v) -> all.put(k, v.json()) } }
            try { keep("prefs", all.toString()) } catch (e: Exception) { Log.w("Lumen", "box: $e") }
        }
        if (now) { later.submit { send() }.get(); return }
        synchronized(prefs) { if (asked) return; asked = true }
        later.execute { send() }
    }

    /** Android's settings interface, kept by the gate. */
    private class Prefs(from: JSONObject) : SharedPreferences {
        private val map = HashMap<String, Any>()
        private val listeners = WeakHashMap<SharedPreferences.OnSharedPreferenceChangeListener, Boolean>()

        init {
            for (k in from.keys()) {
                val o = from.optJSONObject(k) ?: continue
                map[k] = when (o.optString("t")) {
                    "s" -> o.getString("v"); "i" -> o.getInt("v"); "l" -> o.getString("v").toLong(); "f" -> o.getDouble("v").toFloat(); "b" -> o.getBoolean("v")
                    "m" -> o.getJSONArray("v").let { a -> (0 until a.length()).mapTo(LinkedHashSet()) { a.getString(it) } }
                    else -> continue
                }
            }
        }
        @Synchronized fun json(): JSONObject = JSONObject().also { all -> map.forEach { (k, v) ->
            val (t, x) = when (v) { is String -> "s" to v; is Int -> "i" to v; is Long -> "l" to "$v"; is Float -> "f" to v.toDouble(); is Boolean -> "b" to v; else -> "m" to JSONArray((v as Set<*>).toList()) }
            all.put(k, JSONObject().put("t", t).put("v", x))
        } }

        @Synchronized private fun at(k: String?): Any? = if (k == null) null else map[k]
        @Synchronized override fun getAll(): MutableMap<String, *> = HashMap(map)
        override fun getString(key: String?, d: String?): String? = (at(key) as String?) ?: d
        @Suppress("UNCHECKED_CAST")
        override fun getStringSet(key: String?, d: MutableSet<String>?): MutableSet<String>? = (at(key) as Set<String>?)?.toMutableSet() ?: d
        override fun getInt(key: String?, d: Int): Int = (at(key) as Int?) ?: d
        override fun getLong(key: String?, d: Long): Long = (at(key) as Long?) ?: d
        override fun getFloat(key: String?, d: Float): Float = (at(key) as Float?) ?: d
        override fun getBoolean(key: String?, d: Boolean): Boolean = (at(key) as Boolean?) ?: d
        override fun contains(key: String?): Boolean = at(key) != null
        override fun edit(): SharedPreferences.Editor = Edit()
        @Synchronized override fun registerOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener) { listeners[l] = true }
        @Synchronized override fun unregisterOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener) { listeners.remove(l) }

        private inner class Edit : SharedPreferences.Editor {
            private val new = LinkedHashMap<String, Any?>()
            private var clear = false
            private fun set(k: String?, v: Any?): SharedPreferences.Editor { if (k != null) new[k] = v; return this }
            override fun putString(k: String?, v: String?) = set(k, v)
            override fun putStringSet(k: String?, v: MutableSet<String>?) = set(k, v?.toSet())
            override fun putInt(k: String?, v: Int) = set(k, v)
            override fun putLong(k: String?, v: Long) = set(k, v)
            override fun putFloat(k: String?, v: Float) = set(k, v)
            override fun putBoolean(k: String?, v: Boolean) = set(k, v)
            override fun remove(k: String?) = set(k, null)
            override fun clear(): SharedPreferences.Editor { clear = true; return this }
            private fun write(now: Boolean) {
                val (changed, who) = synchronized(this@Prefs) {
                    val c = ArrayList<String>()
                    if (clear) { c.addAll(map.keys - new.keys); map.clear() }
                    for ((k, v) in new) { if (v == null) { if (map.remove(k) != null) c.add(k) } else if (map.put(k, v) != v) c.add(k) }
                    c to listeners.keys.toList()
                }
                if (changed.isEmpty()) return
                keepSettings(now)
                if (who.isNotEmpty()) Handler(Looper.getMainLooper()).post { for (k in changed) who.forEach { it.onSharedPreferenceChanged(this@Prefs, k) } }
            }
            override fun commit(): Boolean { write(true); return true }
            override fun apply() = write(false)
        }
    }

    // ---------------------------------------------------------------- cookies

    /** The cookies of this source's sites, and what a site's own page gave for it when you passed its check. */
    class Cookies(from: JSONArray) {
        private class One(val c: Cookie, val at: Long)
        private val all = ArrayList<One>()

        init {
            for (i in 0 until from.length()) Gate.quietly {
                val o = from.getJSONObject(i)
                val b = Cookie.Builder().name(o.getString("n")).value(o.getString("v")).path(o.getString("p")).expiresAt(o.getLong("e"))
                if (o.optBoolean("ho")) b.hostOnlyDomain(o.getString("d")) else b.domain(o.getString("d"))
                if (o.optBoolean("s")) b.secure()
                if (o.optBoolean("h")) b.httpOnly()
                all.add(One(b.build(), o.optLong("at")))
            }
        }
        private fun changed() {
            val a = JSONArray(all.map { x -> x.c.let { JSONObject().put("n", it.name).put("v", it.value).put("p", it.path).put("e", it.expiresAt).put("d", it.domain).put("ho", it.hostOnly).put("s", it.secure).put("h", it.httpOnly).put("at", x.at) } })
            later.execute { try { keep("cookies", a.toString()) } catch (e: Exception) { Log.w("Lumen", "box: $e") } }
        }
        fun put(l: List<Cookie>) {
            if (l.isEmpty()) return
            synchronized(all) {
                val now = System.currentTimeMillis()
                var other = false
                for (c in l) {
                    val i = all.indexOfFirst { it.c.name == c.name && it.c.domain == c.domain && it.c.path == c.path }
                    if (c.expiresAt <= now) { if (i >= 0) { all.removeAt(i); other = true }; continue }
                    if (i >= 0) { if (all[i].c.value != c.value) other = true; all[i] = One(c, now) } else { all.add(One(c, now)); other = true }
                }
                while (all.size > 600) all.removeAt(0)
                if (other) changed()
            }
        }
        fun of(url: HttpUrl): List<Cookie> {
            // What you got on the site's own page counts, unless the site gave the source something newer.
            val (at, page) = try { ask(Talk.COOKIES, { it.writeString(url.toString()) }) { it.readLong() to it.readString().orEmpty() } } catch (_: Exception) { 0L to "" }
            val web = if (page.isEmpty()) emptyList() else page.split(';').mapNotNull { Cookie.parse(url, it.trim()) }
            val now = System.currentTimeMillis()
            val own = synchronized(all) { all.filter { it.c.expiresAt > now && it.c.matches(url) } }
            val new = own.filter { it.at > at || web.none { w -> w.name == it.c.name } }.map { it.c }
            return new + web.filter { w -> new.none { it.name == w.name } }
        }
        fun remove(url: HttpUrl, names: List<String>?): Int = synchronized(all) {
            val old = all.filter { it.c.matches(url) && (names == null || it.c.name in names) }
            if (old.isNotEmpty()) { all.removeAll(old.toSet()); changed() }
            old.size
        }
        fun clear() = synchronized(all) { all.clear(); changed() }
    }

    // ---------------------------------------------------------------- lines to servers

    /** Names are looked up by the gate. Here each one only gets a stand-in, so connections to different servers stay apart. */
    val names = object : Dns {
        override fun lookup(hostname: String): List<InetAddress> = listOf(InetAddress.getByAddress(hostname, MessageDigest.getInstance("MD5").digest(hostname.toByteArray()).also { it[0] = 0xfd.toByte() }))
    }
    val sockets = object : SocketFactory() {
        override fun createSocket(): Socket = LineSocket()
        override fun createSocket(h: String, p: Int): Socket = LineSocket().apply { connect(InetSocketAddress(InetAddress.getByAddress(h, ByteArray(4)), p)) }
        override fun createSocket(h: String, p: Int, l: InetAddress?, lp: Int): Socket = createSocket(h, p)
        override fun createSocket(a: InetAddress, p: Int): Socket = LineSocket().apply { connect(InetSocketAddress(a, p)) }
        override fun createSocket(a: InetAddress, p: Int, l: InetAddress?, lp: Int): Socket = createSocket(a, p)
    }
    private class LineSocket : Socket(LineImpl())

    /** Android's sockets with a line of the gate under them. */
    private class LineImpl : SocketImpl() {
        private var line: ParcelFileDescriptor? = null
        private val options = HashMap<Int, Any?>()
        @Volatile private var timeout = 0
        @Volatile private var closed = false
        private var ended = false

        override fun create(stream: Boolean) { if (!stream) throw SocketException("Only lines, no single messages") }
        override fun connect(host: String, port: Int) = connect(InetSocketAddress(InetAddress.getByAddress(host, ByteArray(4)), port), 0)
        override fun connect(address: InetAddress, port: Int) = connect(InetSocketAddress(address, port), 0)
        override fun connect(address: SocketAddress, timeout: Int) {
            val a = address as? InetSocketAddress ?: throw SocketException("Unknown kind of address")
            val host = a.hostString
            val f = ask(Talk.CONNECT, { it.writeString(host); it.writeInt(a.port); it.writeInt(timeout) }) { ParcelFileDescriptor.CREATOR.createFromParcel(it) }
            line = f
            fd = f.fileDescriptor
            this.address = a.address ?: InetAddress.getByAddress(host, ByteArray(4))
            port = a.port
            localport = 1
            if (closed) { close(); throw SocketException("Socket closed") }
            // The first byte says whether the server answered.
            val old = this.timeout
            this.timeout = if (timeout > 0) timeout + 2000 else 60_000
            try {
                if (input.read() == 1) return
                val n = maxOf(0, input.read()) * 256 + maxOf(0, input.read())
                val (kind, text) = String(input.readNBytesOr(n)).let { it.substringBefore(' ') to it.substringAfter(' ') }
                close()
                throw when (kind) { "home" -> AtHome(text); "unknown" -> UnknownHostException(host); "slow" -> SocketTimeoutException("$host didn't answer"); else -> ConnectException(text.ifEmpty { host }) }
            } finally { this.timeout = old }
        }
        private fun InputStream.readNBytesOr(n: Int): ByteArray { val b = ByteArray(n); var i = 0; while (i < n) { val x = read(b, i, n - i); if (x < 0) break; i += x }; return b.copyOf(i) }

        private fun ready(what: Int, ms: Int): FileDescriptor {
            val f = line?.fileDescriptor
            if (closed || f == null || !f.valid()) throw SocketException("Socket closed")
            try {
                val p = StructPollfd().apply { this.fd = f; events = what.toShort() }
                if (Os.poll(arrayOf(p), if (ms <= 0) -1 else ms) == 0) throw SocketTimeoutException("timeout")
            } catch (e: ErrnoException) { throw SocketException(if (closed) "Socket closed" else e.message) }
            if (closed) throw SocketException("Socket closed")
            return f
        }
        private val input = object : InputStream() {
            override fun read(): Int { val b = ByteArray(1); return if (read(b, 0, 1) < 1) -1 else b[0].toInt() and 255 }
            override fun read(b: ByteArray, off: Int, len: Int): Int {
                if (len == 0) return 0
                if (ended) return -1
                while (true) {
                    val f = ready(OsConstants.POLLIN, timeout)
                    try { val n = Os.read(f, b, off, len); if (n <= 0) { ended = true; return -1 }; return n } catch (e: ErrnoException) {
                        if (e.errno == OsConstants.EAGAIN || e.errno == OsConstants.EINTR) continue
                        throw SocketException(if (closed) "Socket closed" else e.message)
                    }
                }
            }
            override fun close() = this@LineImpl.close()
        }
        private val output = object : OutputStream() {
            override fun write(b: Int) = write(byteArrayOf(b.toByte()), 0, 1)
            override fun write(b: ByteArray, off: Int, len: Int) {
                var (at, left) = off to len
                while (left > 0) {
                    val f = ready(OsConstants.POLLOUT, 0)
                    try { val n = Os.write(f, b, at, left); at += n; left -= n } catch (e: ErrnoException) {
                        if (e.errno == OsConstants.EAGAIN || e.errno == OsConstants.EINTR) continue
                        throw SocketException(if (closed) "Socket closed" else e.message)
                    }
                }
            }
            override fun close() = this@LineImpl.close()
        }
        override fun getInputStream(): InputStream = input
        override fun getOutputStream(): OutputStream = output
        override fun available(): Int = 0
        override fun shutdownInput() { ended = true; line?.let { l -> Gate.quietly { Os.shutdown(l.fileDescriptor, OsConstants.SHUT_RD) } } }
        override fun shutdownOutput() { line?.let { l -> Gate.quietly { Os.shutdown(l.fileDescriptor, OsConstants.SHUT_WR) } } }
        override fun close() {
            closed = true
            val l = line ?: return
            line = null
            // (whoever still waits for something on it wakes up)
            Gate.quietly { Os.shutdown(l.fileDescriptor, OsConstants.SHUT_RDWR) }
            Gate.quietly { l.close() }
        }
        override fun setOption(id: Int, value: Any?) { if (id == SocketOptions.SO_TIMEOUT) timeout = (value as? Int) ?: 0; options[id] = value }
        override fun getOption(id: Int): Any? = when (id) {
            SocketOptions.SO_TIMEOUT -> timeout
            SocketOptions.TCP_NODELAY -> true
            SocketOptions.SO_LINGER -> options[id] ?: -1
            SocketOptions.SO_RCVBUF, SocketOptions.SO_SNDBUF -> options[id] ?: 65536
            SocketOptions.IP_TOS -> options[id] ?: 0
            SocketOptions.SO_BINDADDR -> InetAddress.getLoopbackAddress()
            else -> options[id] ?: false
        }
        override fun bind(host: InetAddress, port: Int) {}
        override fun listen(backlog: Int) = throw SocketException("A source can't be called")
        override fun accept(s: SocketImpl) = throw SocketException("A source can't be called")
        override fun sendUrgentData(data: Int) = throw SocketException("Not on this line")
    }

    /** An address on the phone or in the home network, which you didn't type in the source's settings. */
    class AtHome(message: String) : IOException(message)
}
