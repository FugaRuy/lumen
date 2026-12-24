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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The process that Mihon's sources run in, apart from the rest of Lumen: one that crashes or hangs doesn't take the app
 * along, and its web pages don't share cookies with the YouTube sign-in.
 *
 * Lumen's engine (src/ext.rs) asks its questions over a socket file only Lumen itself can open. One question per
 * connection: length and JSON one way; length and JSON, length and bytes (a picture) back.
 */
class SourcesService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val threads = Executors.newCachedThreadPool { r -> Thread(r, "lumen-source").apply { isDaemon = true } }
    private var server: LocalServerSocket? = null
    /** Android closes a socket nobody holds on to, also when a server still uses it. */
    private var bound: LocalSocket? = null

    override fun onBind(intent: Intent?): IBinder = Binder()
    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int = START_NOT_STICKY

    override fun onCreate() {
        super.onCreate()
        prepare()
        Thread({ serve() }, "lumen-sources").start()
    }

    override fun onDestroy() {
        try { server?.close() } catch (_: Exception) {}
        // Nothing is bound any more: the memory all those classes take goes back to the phone.
        Process.killProcess(Process.myPid())
    }

    private fun serve() {
        val host = try { Host(application) } catch (t: Throwable) { Log.e("Lumen", "sources: can't start", t); return }
        val file = File(cacheDir, SOCKET)
        try {
            file.delete()
            val s = LocalSocket().also { bound = it }
            s.bind(LocalSocketAddress(file.absolutePath, LocalSocketAddress.Namespace.FILESYSTEM))
            val server = LocalServerSocket(s.fileDescriptor)
            this.server = server
            Log.i("Lumen", "sources: ready")
            while (true) { val c = server.accept(); threads.execute { talk(c, host) } }
        } catch (t: Throwable) { Log.i("Lumen", "sources: closed (${t.message})") }
    }

    private fun talk(c: LocalSocket, host: Host) {
        try {
            // Only Lumen itself (and the phone's owner with full access, for the tests).
            if (c.peerCredentials.uid != Process.myUid() && c.peerCredentials.uid != 0) { c.close(); return }
            val input = DataInputStream(c.inputStream)
            val n = input.readInt()
            if (n !in 2..16_000_000) { c.close(); return }
            val q = JSONObject(String(ByteArray(n).also { input.readFully(it) }))
            val done = AtomicBoolean()
            val job = scope.launch {
                val a = try { host.answer(q) } catch (t: Throwable) {
                    if (t is kotlinx.coroutines.CancellationException) { quietly { c.close() }; throw t }
                    val p = Host.problem(t)
                    Log.w("Lumen", "sources: ${q.optString("op")} ${q.optString("id")}: ${p.optString("error")}", t)
                    Answer(p)
                }
                done.set(true)
                quietly {
                    val out = DataOutputStream(c.outputStream.buffered(64 * 1024))
                    val j = a.json.toString().toByteArray()
                    out.writeInt(j.size); out.write(j)
                    out.writeInt(a.bytes?.size ?: 0); a.bytes?.let { out.write(it) }
                    out.flush()
                }
                quietly { c.shutdownOutput(); c.close() }
            }
            // Lumen hung up (you left the page): stop asking the site.
            val gone = try { input.read() } catch (_: Exception) { -1 }
            if (gone == -1 && !done.get()) job.cancel()
        } catch (t: Throwable) { Log.w("Lumen", "sources: $t"); quietly { c.close() } }
    }

    private inline fun quietly(f: () -> Unit) { try { f() } catch (_: Exception) {} }

    companion object {
        const val SOCKET = "sources.sock"
        private var prepared = false

        /** Before anything here shows or reads a web page: a cookie jar of its own. */
        @Synchronized fun prepare() {
            if (prepared) return
            prepared = true
            try { WebView.setDataDirectorySuffix("sources") } catch (t: Throwable) { Log.w("Lumen", "sources: $t") }
        }
    }
}
