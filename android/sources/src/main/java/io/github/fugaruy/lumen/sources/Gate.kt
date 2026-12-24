package io.github.fugaruy.lumen.sources

import android.app.Service
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Binder
import android.os.Build
import android.os.IBinder
import android.os.Parcel
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.system.Os
import android.system.OsConstants
import android.util.Log
import android.webkit.CookieManager
import eu.kanade.tachiyomi.network.NetworkHelper
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Between Lumen and the sources you installed. No code of a source runs here. Each source file has a closed box of its own
 * (BoxService: a process Android gives no files, no internet and no permissions). A box can't do more than answer the
 * questions it gets, and ask this gate for a line to a server. The gate notes where each one goes, and doesn't let any of
 * them into the phone or the home network, unless you typed that address in the source's own settings.
 */
class Gate(private val service: Service) {
    private val app: Context = service.applicationContext
    private val reader = ApkReader(app)
    private val kept = HashMap<String, Kept>()
    private val boxes = LinkedHashMap<String, Box>()
    private val threads = Executors.newCachedThreadPool { r -> Thread(r, "lumen-gate").apply { isDaemon = true } }
    /** Several at the same time only since Android 10; before that one box, for one source file after the other. */
    private val most = if (Build.VERSION.SDK_INT >= 29) 5 else 1
    private var number = 0

    init {
        here = this
        threads.execute { while (true) { SystemClock.sleep(20_000); tidy() } }
    }

    private fun kept(pkg: String): Kept = synchronized(kept) { kept.getOrPut(pkg) { Kept(dir(app), pkg) } }

    // ---------------------------------------------------------------- questions

    /** What the gate answers itself; null: it's for the source. */
    fun answer(q: JSONObject): JSONObject? = when (q.getString("op")) {
        "hello" -> JSONObject().put("lib", ApkReader.LIB)
        "read" -> reader.read(File(q.getString("path"))).json()
        // For Lumen's own rule files, which run no code: what the site's own page gave.
        "cookies" -> JSONObject().put("cookies", CookieManager.getInstance().getCookie(q.getString("url")).orEmpty()).put("ua", NetworkHelper.userAgent)
        "hosts" -> JSONObject().put("hosts", kept(q.getString("pkg")).hosts())
        // Sources you took off the phone: what they kept goes too.
        "clean" -> {
            val stay = q.getJSONArray("pkgs").let { a -> (0 until a.length()).map { a.getString(it) } }
            files(app).map { it.name.removeSuffix(".json") }.filter { it !in stay }.forEach { p -> close(p); synchronized(kept) { kept.remove(p) }; File(dir(app), "$p.json").delete() }
            JSONObject()
        }
        else -> null
    }

    /** Asks the source: opens its box when it isn't open, and hands over a line on which the answer comes. */
    fun ask(q: JSONObject): Line {
        val b = box(q.getString("path"), q.getLong("code"))
        try {
            if (q.getString("op") == "forget") { val u = q.getString("url"); forget(u); domain(u)?.let { b.kept.unchecked(it) } }
            val pair = ParcelFileDescriptor.createSocketPair()
            val d = Parcel.obtain()
            try {
                pair[1].writeToParcel(d, 0)
                if (b.binder?.transact(Talk.ASK, d, null, IBinder.FLAG_ONEWAY) != true) throw Refused(STOPPED)
            } catch (e: android.os.RemoteException) { pair[0].close(); drop(b); throw Refused(STOPPED) } finally { d.recycle(); pair[1].close() }
            q.remove("path"); q.remove("code")
            Talk.put(FileOutputStream(pair[0].fileDescriptor), q)
            return Line(b, pair[0], q)
        } catch (t: Throwable) { release(b); throw t }
    }

    /** One question under way. */
    inner class Line(private val box: Box, private val fd: ParcelFileDescriptor, private val q: JSONObject) {
        val input: InputStream = FileInputStream(fd.fileDescriptor)
        private val over = java.util.concurrent.atomic.AtomicBoolean()
        /** The words of the answer. What the gate has to know from them, it takes. */
        fun words(): JSONObject {
            val a = try { Talk.json(input, Talk.MAX_ANSWER) } catch (_: java.io.IOException) { throw Refused(STOPPED) }
            val check = a.optString("check")
            if (check.isNotEmpty()) {
                val u = check.toHttpUrlOrNull()
                // A page the source wants you to see: only of a site it really went to, and never one where you sign in to Google.
                if (u == null || !box.kept.wentTo(u.host) || (quiet { u.topPrivateDomain() } ?: u.host) in listOf("google.com", "youtube.com")) return JSONObject().put("error", "The source asked for the page of a site it has nothing to do with, so Lumen doesn't open it")
                box.kept.asks(domain(check) ?: u.host)
            }
            if (q.optString("op") == "pref" && !a.has("error")) (q.opt("value") as? String)?.let { box.kept.typed(it) }
            return a
        }
        /** Hangs up: a source that's still busy with it stops. */
        fun close() { if (over.getAndSet(true)) return; quietly { Os.shutdown(fd.fileDescriptor, OsConstants.SHUT_RDWR) }; quietly { fd.close() }; release(box) }
    }

    // ---------------------------------------------------------------- boxes

    inner class Box(val pkg: String, val path: String, val code: Long, private val stamp: Long, private val info: ApkInfo) : ServiceConnection {
        val kept: Kept = this@Gate.kept(pkg)
        @Volatile var binder: IBinder? = null
        @Volatile var trouble: String? = null
        val ready = CountDownLatch(1)
        var busy = 0
        var last = SystemClock.elapsedRealtime()
        fun fits(path: String, code: Long, stamp: Long) = this.path == path && this.code == code && this.stamp == stamp

        fun open() {
            val i = Intent(app, BoxService::class.java)
            val ok = try {
                if (Build.VERSION.SDK_INT >= 29) service.bindIsolatedService(i, Context.BIND_AUTO_CREATE, "s${++number}", threads, this)
                else service.bindService(i, this, Context.BIND_AUTO_CREATE)
            } catch (e: Exception) { Log.w("Lumen", "box: $e"); false }
            if (!ok) { trouble = "Android didn't open the closed box this source runs in"; ready.countDown() }
        }
        override fun onServiceConnected(n: ComponentName, b: IBinder) { threads.execute { load(b) } }
        override fun onServiceDisconnected(n: ComponentName) { Log.w("Lumen", "box: $pkg stopped"); drop(this) }

        private fun load(b: IBinder) {
            val d = Parcel.obtain(); val r = Parcel.obtain()
            try {
                kept.save()
                ParcelFileDescriptor.open(File(path), ParcelFileDescriptor.MODE_READ_ONLY).use { f -> ParcelFileDescriptor.open(kept.file, ParcelFileDescriptor.MODE_READ_ONLY).use { k ->
                    d.writeStrongBinder(Door(this))
                    d.writeString(JSONObject().put("name", info.name).put("pkg", pkg).put("classes", JSONArray(info.classes)).put("ua", NetworkHelper.userAgent).toString())
                    f.writeToParcel(d, 0); k.writeToParcel(d, 0)
                    b.transact(Talk.LOAD, d, r, 0)
                } }
                val t = r.readString()
                if (t == null || t != "") trouble = t ?: STOPPED else binder = b
            } catch (t: Throwable) { Log.w("Lumen", "box: $pkg", t); trouble = STOPPED } finally { d.recycle(); r.recycle(); ready.countDown() }
        }
        fun close() { quietly { service.unbindService(this) }; kept.save() }
    }

    /** The box of a source file, opened when needed. It counts as busy until `release`. */
    private fun box(path: String, code: Long): Box {
        val file = File(path)
        if (!file.exists()) throw Refused("Its file is gone. Install it again from its store")
        val stamp = file.lastModified()
        val b = synchronized(boxes) {
            boxes.values.firstOrNull { it.path == path }?.let { if (it.fits(path, code, stamp)) { it.busy++; return@synchronized it }; boxes.remove(it.pkg); it.close() }
            val info = reader.read(file)
            if (!info.fits()) throw Refused(ApkReader.old(info))
            // Room for one more: the one that's been quiet the longest closes.
            val end = SystemClock.elapsedRealtime() + 60_000
            while (boxes.size >= most) {
                val quiet = boxes.values.filter { it.busy == 0 }.minByOrNull { it.last }
                if (quiet != null) { boxes.remove(quiet.pkg); quiet.close(); continue }
                val left = end - SystemClock.elapsedRealtime()
                if (left <= 0) throw Refused("Too many sources are busy at the same time. Try again in a moment")
                (boxes as java.lang.Object).wait(left)
            }
            Box(info.pkg, path, code, stamp, info).also { it.busy = 1; boxes[info.pkg] = it; it.open() }
        }
        if (!b.ready.await(30, TimeUnit.SECONDS)) b.trouble = "The source took too long to start"
        b.trouble?.let { release(b); drop(b); throw Refused(it) }
        return b
    }
    private fun release(b: Box) = synchronized(boxes) { b.busy--; b.last = SystemClock.elapsedRealtime(); (boxes as java.lang.Object).notifyAll() }
    private fun drop(b: Box) { synchronized(boxes) { if (boxes[b.pkg] === b) boxes.remove(b.pkg); (boxes as java.lang.Object).notifyAll() }; b.close() }
    private fun close(pkg: String) { synchronized(boxes) { boxes.remove(pkg) }?.close() }
    /** A box nobody asked anything for two minutes closes: the memory goes back to the phone. */
    private fun tidy() {
        val old = synchronized(boxes) { boxes.values.filter { it.busy == 0 && SystemClock.elapsedRealtime() - it.last > 120_000 }.onEach { boxes.remove(it.pkg) } }
        old.forEach { it.close() }
        synchronized(kept) { kept.values.toList() }.forEach { it.save() }
    }
    fun closeAll() { synchronized(boxes) { boxes.values.toList().also { boxes.clear() } }.forEach { it.close() }; here = null }

    // ---------------------------------------------------------------- the door of a box

    /** All a box can ask for. Each box has its own, so it can only speak for itself. */
    private inner class Door(private val box: Box) : Binder() {
        private val parts = HashMap<String, Array<ByteArray?>>()

        override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
            when (code) {
                Talk.CONNECT -> {
                    val (host, port, time) = Triple(data.readString().orEmpty().take(253), data.readInt(), data.readInt())
                    val pair = ParcelFileDescriptor.createSocketPair()
                    threads.execute { connect(pair[0], host, port, time) }
                    try { reply?.let { pair[1].writeToParcel(it, 0) } } finally { pair[1].close() }
                }
                Talk.COOKIES -> {
                    val url = data.readString().orEmpty()
                    val at = domain(url)?.let { box.kept.checkedAt(it) } ?: 0L
                    reply?.writeLong(at)
                    reply?.writeString(if (at == 0L) "" else CookieManager.getInstance().getCookie(url).orEmpty())
                }
                Talk.KEEP -> {
                    val what = data.readString().orEmpty(); val i = data.readInt(); val n = data.readInt(); val b = data.createByteArray() ?: return true
                    if (n !in 1..40 || i !in 0 until n) return true
                    val whole = synchronized(parts) {
                        val p = parts[what].let { if (it == null || i == 0 || it.size != n) arrayOfNulls<ByteArray>(n).also { a -> parts[what] = a } else it }
                        p[i] = b
                        if (p.all { it != null }) { parts.remove(what); p.requireNoNulls().fold(ByteArray(0)) { a, x -> a + x } } else null
                    }
                    if (whole != null) try { box.kept.put(what, whole) } catch (e: org.json.JSONException) { Log.w("Lumen", "box: $e") }
                }
                else -> return super.onTransact(code, data, reply, flags)
            }
            return true
        }

        /** A line to a server: first one byte that says it's there (or what went wrong), then whatever the two say to each other. */
        private fun connect(line: ParcelFileDescriptor, host: String, port: Int, time: Int) {
            val out = FileOutputStream(line.fileDescriptor)
            val s = try { reach(host, port, if (time <= 0) 30_000 else time) } catch (t: Throwable) {
                quietly {
                    val (kind, text) = when (t) { is Refused -> "home" to t.message.orEmpty(); is UnknownHostException -> "unknown" to host; is SocketTimeoutException -> "slow" to host; else -> "no" to (t.message ?: "$t") }
                    val b = "$kind $text".toByteArray().take(2000).toByteArray()
                    out.write(byteArrayOf(0, (b.size shr 8).toByte(), b.size.toByte()) + b)
                }
                quietly { line.close() }
                return
            }
            box.kept.went(host)
            fun hangUp() { quietly { s.close() }; quietly { Os.shutdown(line.fileDescriptor, OsConstants.SHUT_RDWR) } }
            quietly { out.write(1) }
            val back = threads.submit {
                try { pump(FileInputStream(line.fileDescriptor), s.getOutputStream()); quietly { s.shutdownOutput() } } catch (_: Exception) { hangUp() }
            }
            try { pump(s.getInputStream(), out); quietly { Os.shutdown(line.fileDescriptor, OsConstants.SHUT_WR) } } catch (_: Exception) { hangUp() }
            // The other direction may still have something to say; then both ends close.
            quietly { back.get(10, TimeUnit.MINUTES) }
            hangUp()
            quietly { back.get(5, TimeUnit.SECONDS) }
            quietly { line.close() }
        }

        private fun reach(host: String, port: Int, time: Int): Socket {
            if (host.isEmpty() || port !in 1..65535) throw UnknownHostException(host)
            val all = InetAddress.getAllByName(host).toList()
            val may = if (box.kept.isMine(host)) all else all.filter { !Kept.atHome(it) }
            if (may.isEmpty()) throw Refused(
                if (':' in host || '.' !in host || host.all { it.isDigit() || it == '.' }) "This source wants to reach $host, on this phone or in your home network. Lumen only lets it if you type that address in the source's settings"
                else "$host points to your own network instead of the internet. Your internet provider or an ad blocker blocks it like that")
            var last: Exception? = null
            val end = SystemClock.elapsedRealtime() + time
            for ((i, a) in may.withIndex()) {
                val left = end - SystemClock.elapsedRealtime()
                if (left <= 0) break
                // One address that doesn't answer (often the newer kind, IPv6) doesn't use up all the time.
                val t = if (i < may.size - 1) minOf(left, 4000L) else left
                val s = Socket()
                try { s.tcpNoDelay = true; s.connect(InetSocketAddress(a, port), t.toInt()); return s } catch (e: Exception) { quietly { s.close() }; last = e }
            }
            throw last ?: SocketTimeoutException(host)
        }
    }

    companion object {
        const val STOPPED = "The source stopped unexpectedly. Try again; if it keeps happening, look for an update of it"
        @Volatile private var here: Gate? = null

        /** "https://www.site.org/a" → "site.org". */
        fun domain(url: String): String? = url.toHttpUrlOrNull()?.let { quiet { it.topPrivateDomain() } ?: it.host }

        private fun dir(c: Context) = File(c.filesDir, "boxes")
        private fun files(c: Context): List<File> = dir(c).listFiles().orEmpty().filter { it.name.endsWith(".json") }

        /** You were on a site's own page (SiteCheck): the sources that asked for it get what it gave you, no others. */
        fun checked(c: Context, url: String) {
            val d = domain(url) ?: return
            val g = here
            files(c).map { it.name.removeSuffix(".json") }.map { g?.kept(it) ?: Kept(dir(c), it) }.filter { it.asked(d) }.forEach { it.checked(d, System.currentTimeMillis()) }
        }

        /** Throws away what a site remembers about you (sign-ins and passed checks). */
        fun forget(url: String) {
            val c = CookieManager.getInstance()
            c.getCookie(url).orEmpty().split(';').map { it.substringBefore('=').trim() }.filter { it.isNotEmpty() }.forEach { c.setCookie(url, "$it=; Max-Age=0; Path=/") }
            c.flush()
        }

        fun pump(from: InputStream, to: OutputStream) { val b = ByteArray(64 * 1024); while (true) { val n = from.read(b); if (n < 0) return; to.write(b, 0, n) } }
        inline fun quietly(f: () -> Unit) { try { f() } catch (_: Exception) {} }
        inline fun <T> quiet(f: () -> T?): T? = try { f() } catch (_: Exception) { null } catch (_: LinkageError) { null }
    }
}
