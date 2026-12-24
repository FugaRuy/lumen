package io.github.fugaruy.lumen.sources

import android.app.Service
import android.content.Intent
import android.os.Binder
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Parcel
import android.os.ParcelFileDescriptor
import android.os.Process
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import okhttp3.OkHttp
import org.json.JSONObject
import java.io.FileInputStream
import java.io.FileOutputStream
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The closed box a source runs in. Android starts it as an "isolated" process: a user of its own without any rights. It
 * can't open Lumen's files, can't use the internet, and can't see other apps or other boxes. The gate (Gate.kt) hands it
 * the source's file and what that source kept, and answers when it asks for a line to a server.
 */
class BoxService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val threads = Executors.newCachedThreadPool { r -> Thread(r, "lumen-box").apply { isDaemon = true } }
    @Volatile private var host: Host? = null

    private val questions = object : Binder() {
        override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
            when (code) {
                Talk.LOAD -> {
                    val door = data.readStrongBinder()
                    val what = JSONObject(data.readString().orEmpty())
                    val file = ParcelFileDescriptor.CREATOR.createFromParcel(data)
                    val kept = ParcelFileDescriptor.CREATOR.createFromParcel(data)
                    reply?.writeString(load(door, what, file, kept))
                }
                Talk.ASK -> { val line = ParcelFileDescriptor.CREATOR.createFromParcel(data); threads.execute { answer(line) } }
                else -> return super.onTransact(code, data, reply, flags)
            }
            return true
        }
    }

    override fun onBind(intent: Intent?): IBinder = questions
    override fun onDestroy() { Process.killProcess(Process.myPid()) }

    override fun onCreate() {
        super.onCreate()
        // Something a source started on the main thread may fail there (a web page, a message on the screen): that shouldn't
        // take the whole box along.
        Handler(Looper.getMainLooper()).post { while (true) { try { Looper.loop(); break } catch (t: Throwable) { Host.noticed(t); Log.w("Lumen", "box: on its main thread", t) } } }
    }

    /** "" when it's ready, else what went wrong. */
    private fun load(door: IBinder, what: JSONObject, file: ParcelFileDescriptor, kept: ParcelFileDescriptor): String {
        if (host != null) return "This box already has a source"
        return try {
            OkHttp.initialize(applicationContext)
            val mine = kept.use { FileInputStream(it.fileDescriptor).readBytes() }
            Outside.start(door, JSONObject(String(mine)), what.getString("ua"))
            val apk = file.use { FileInputStream(it.fileDescriptor).readBytes() }
            host = Host(this, what, apk)
            ""
        } catch (t: Throwable) {
            Log.w("Lumen", "box: ${what.optString("name")}", t)
            Host.problem(t).optString("error").ifEmpty { "This source can't be started" }
        }
    }

    private fun answer(line: ParcelFileDescriptor) {
        val fd = line.fileDescriptor
        try {
            val q = Talk.json(FileInputStream(fd), Talk.MAX_QUESTION)
            val done = AtomicBoolean()
            val job = scope.launch {
                val a = try { host!!.answer(q) } catch (t: Throwable) {
                    if (t is kotlinx.coroutines.CancellationException) throw t
                    Log.w("Lumen", "box: ${q.optString("op")} ${q.optString("id")}", t)
                    Answer(Host.problem(t))
                }
                done.set(true)
                Gate.quietly { Talk.put(FileOutputStream(fd), a) }
                Gate.quietly { android.system.Os.shutdown(fd, android.system.OsConstants.SHUT_WR) }
            }
            // The gate hangs up when nobody waits for the answer any more: stop asking the site.
            val n = try { FileInputStream(fd).read() } catch (_: Exception) { -1 }
            if (n == -1 && !done.get()) job.cancel()
            kotlinx.coroutines.runBlocking { job.join() }
        } catch (t: Throwable) { Log.w("Lumen", "box: $t") } finally { Gate.quietly { line.close() } }
    }
}
