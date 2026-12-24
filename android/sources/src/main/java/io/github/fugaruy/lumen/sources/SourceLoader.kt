package io.github.fugaruy.lumen.sources

import android.os.Build
import dalvik.system.InMemoryDexClassLoader
import java.io.ByteArrayInputStream
import java.io.InputStream
import java.net.URL
import java.net.URLConnection
import java.net.URLStreamHandler
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.zip.ZipInputStream

/**
 * Loads a source's classes from memory: a box can't open files, it only gets their contents. Classes are looked up the way
 * Mihon does it: Android's own first, then the source's, then what Lumen gives to sources.
 */
object SourceLoader {
    fun load(apk: ByteArray, host: ClassLoader): ClassLoader {
        val code = sortedMapOf<Int, ByteArray>()
        val files = HashMap<String, ByteArray>()
        ZipInputStream(ByteArrayInputStream(apk)).use { z ->
            while (true) {
                val e = z.nextEntry ?: break
                val dex = Regex("classes(\\d*)\\.dex").matchEntire(e.name)
                when {
                    e.isDirectory -> {}
                    dex != null -> code[dex.groupValues[1].toIntOrNull() ?: 1] = z.readBytes()
                    // (words in other languages, and the like)
                    listOf("res/", "lib/", "META-INF/").none { e.name.startsWith(it) } && e.name !in listOf("AndroidManifest.xml", "resources.arsc") -> files[e.name] = z.readBytes()
                }
            }
        }
        if (code.isEmpty()) throw Refused("There's no program in this file")
        val under = Under(code.values.flatMap(::classes).toSet(), files, host)
        val dex = code.values.map { ByteBuffer.wrap(it) }
        return if (Build.VERSION.SDK_INT >= 27) InMemoryDexClassLoader(dex.toTypedArray(), under) else InMemoryDexClassLoader(dex.first(), under)
    }

    /** Under the source's own classes: Android's and Lumen's, and the source's files. */
    private class Under(private val own: Set<String>, private val files: Map<String, ByteArray>, private val host: ClassLoader) : ClassLoader(host) {
        private val android: ClassLoader? = Any::class.java.classLoader

        override fun loadClass(name: String, resolve: Boolean): Class<*> {
            if (android != null) try { return android.loadClass(name) } catch (_: ClassNotFoundException) {}
            // The source brings this one itself: the loader on top of this finds it there.
            if (name in own) throw ClassNotFoundException(name)
            return host.loadClass(name)
        }
        override fun getResource(name: String): URL? = findResource(name) ?: host.getResource(name)
        override fun findResource(name: String): URL? {
            val b = files[name] ?: return null
            return URL(null, "lumen:/$name", object : URLStreamHandler() {
                override fun openConnection(u: URL): URLConnection = object : URLConnection(u) {
                    override fun connect() {}
                    override fun getInputStream(): InputStream = ByteArrayInputStream(b)
                    override fun getContentLength(): Int = b.size
                }
            })
        }
    }

    /** The names of the classes in a .dex file (source.android.com/docs/core/runtime/dex-format). */
    fun classes(dex: ByteArray): List<String> {
        val b = ByteBuffer.wrap(dex).order(ByteOrder.LITTLE_ENDIAN)
        val (strings, types, count, defs) = listOf(0x3c, 0x44, 0x60, 0x64).map { b.getInt(it) }
        return (0 until count).map { i ->
            var at = b.getInt(strings + 4 * b.getInt(types + 4 * b.getInt(defs + 32 * i)))
            while (dex[at++] < 0) {} // its length, which isn't needed: it ends with a 0
            val start = at
            while (dex[at] != 0.toByte()) at++
            String(dex, start, at - start).removePrefix("L").removeSuffix(";").replace('/', '.')
        }
    }
}
