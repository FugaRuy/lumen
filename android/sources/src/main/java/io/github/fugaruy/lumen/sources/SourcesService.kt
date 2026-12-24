package io.github.fugaruy.lumen.sources

import android.app.Service
import android.content.Context
import android.content.Intent
import android.net.LocalServerSocket
import android.net.LocalSocket
import android.net.LocalSocketAddress
import android.os.Binder
import android.os.IBinder
import android.os.Process
import android.util.Log
import android.webkit.WebView
import okhttp3.OkHttp
import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.util.concurrent.Executors

/**
 * The process with the gate (Gate.kt): Lumen's own code between its engine and the sources you installed. It also shows a
 * site's own page (SiteCheck), whose cookies are apart from the YouTube sign-in's. The sources themselves aren't here:
 * they're in closed boxes (BoxService).
 *
 * Lumen's engine (src/ext.rs) asks its questions over a socket file only Lumen itself can open, one per connection.
 */
class SourcesService : Service() {
    private val threads = Executors.newCachedThreadPool { r -> Thread(r, "lumen-source").apply { isDaemon = true } }
    private var server: LocalServerSocket? = null
    /** Android closes a socket nobody holds on to, also when a server still uses it. */
    private var bound: LocalSocket? = null
    private var gate: Gate? = null

    override fun onBind(intent: Intent?): IBinder = Binder()
    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int = START_NOT_STICKY

    override fun onCreate() {
        super.onCreate()
        prepare(applicationContext)
        Thread({ serve() }, "lumen-sources").start()
    }

    override fun onDestroy() {
        try { server?.close() } catch (_: Exception) {}
        gate?.closeAll()
        Process.killProcess(Process.myPid())
    }

    private fun serve() {
        val gate = Gate(this).also { this.gate = it }
        val file = File(cacheDir, SOCKET)
        try {
            file.delete()
            val s = LocalSocket().also { bound = it }
            s.bind(LocalSocketAddress(file.absolutePath, LocalSocketAddress.Namespace.FILESYSTEM))
            val server = LocalServerSocket(s.fileDescriptor)
            this.server = server
            Log.i("Lumen", "sources: ready")
            while (true) { val c = server.accept(); threads.execute { Talker(c, gate).talk() } }
        } catch (t: Throwable) { Log.i("Lumen", "sources: closed (${t.message})") }
    }

    /** One question of Lumen's. */
    private inner class Talker(private val c: LocalSocket, private val gate: Gate) {
        @Volatile private var line: Gate.Line? = null
        @Volatile private var gone = false

        fun talk() {
            try {
                // Only Lumen itself (and the phone's owner with full access, for the tests).
                if (c.peerCredentials.uid != Process.myUid() && c.peerCredentials.uid != 0) return
                val q = Talk.json(c.inputStream, Talk.MAX_QUESTION)
                val what = "${q.optString("op")} ${q.optString("id")}"
                // Lumen hung up (you left the page): the source stops with it.
                threads.execute { val n = try { c.inputStream.read() } catch (_: Exception) { -1 }; if (n == -1) { gone = true; line?.close() } }
                var words: JSONObject
                try {
                    val own = gate.answer(q)
                    if (own != null) { Talk.put(c.outputStream, Answer(own)); return }
                    val l = gate.ask(q).also { line = it }
                    if (gone) return
                    words = l.words()
                    words.optString("error").let { if (it.isNotEmpty()) Log.w("Lumen", "sources: $what: $it (${words.optString("kind")})") }
                } catch (t: Throwable) {
                    if (gone) return
                    Log.w("Lumen", "sources: $what: $t")
                    Talk.put(c.outputStream, Answer(JSONObject().put("error", (t as? Refused)?.message ?: "That didn't work (${t.message ?: t.javaClass.simpleName})")))
                    return
                }
                val out = DataOutputStream(c.outputStream.buffered(64 * 1024))
                val j = words.toString().toByteArray()
                out.writeInt(j.size); out.write(j)
                val from = DataInputStream(line!!.input)
                var left = from.readInt().coerceIn(0, 96 shl 20)
                out.writeInt(left)
                val b = ByteArray(64 * 1024)
                while (left > 0) { val n = from.read(b, 0, minOf(left, b.size)); if (n < 0) break; out.write(b, 0, n); left -= n }
                out.flush()
            } catch (t: Throwable) { if (!gone) Log.w("Lumen", "sources: $t") } finally {
                line?.close()
                Gate.quietly { c.shutdownOutput() }
                Gate.quietly { c.close() }
            }
        }
    }

    companion object {
        const val SOCKET = "sources.sock"
        private var prepared = false

        /** Before anything here shows or reads a web page: a cookie jar of its own. */
        @Synchronized fun prepare(c: Context) {
            if (prepared) return
            prepared = true
            OkHttp.initialize(c.applicationContext)
            try { WebView.setDataDirectorySuffix("sources") } catch (t: Throwable) { Log.w("Lumen", "sources: $t") }
        }
    }
}
