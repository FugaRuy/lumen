package io.github.fugaruy.lumen.sources

import android.content.Context
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

/** What's in a source's .apk file, read without running anything from it. */
class ApkInfo(
    val pkg: String, val name: String, val version: String, val code: Long, val lib: String,
    /** 0 fine for everyone · 1 some of it is 18+ · 2 all of it is 18+ */
    val adult: Int,
    /** SHA-256 of the certificates it's signed with. */
    val keys: List<String>,
    val classes: List<String>,
) {
    fun fits() = lib == ApkReader.LIB
    fun json(): JSONObject = JSONObject().put("pkg", pkg).put("name", name).put("version", version).put("code", code).put("lib", lib)
        .put("adult", adult).put("keys", JSONArray(keys)).put("fits", fits()).put("why", if (fits()) "" else ApkReader.old(this))
}

/** Android itself reads the file: who signed it, which version it is and which classes are its sources. */
class ApkReader(private val app: Context) {
    @Suppress("DEPRECATION")
    fun read(file: File): ApkInfo {
        val flags = PackageManager.GET_CONFIGURATIONS or PackageManager.GET_META_DATA or PackageManager.GET_SIGNATURES or
            (if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES else 0)
        val p = app.packageManager.getPackageArchiveInfo(file.absolutePath, flags) ?: throw Refused("That isn't an Android app file (.apk), or it's damaged")
        if (p.reqFeatures.orEmpty().none { it.name == "tachiyomi.extension" }) {
            throw Refused(if (p.reqFeatures.orEmpty().any { it.name == "tachiyomi.animeextension" }) "That's an Aniyomi source (anime). Lumen can only run Mihon's manga sources so far" else "That's an ordinary app, not a source for Mihon")
        }
        val meta = p.applicationInfo?.metaData ?: throw Refused("The file doesn't say what's in it")
        val lib = meta.getFloat("tachiyomix.extensionLib").takeIf { it != 0f }?.toString() ?: p.versionName.orEmpty().substringBeforeLast('.')
        return ApkInfo(
            pkg = p.packageName,
            name = meta.getString("tachiyomix.name") ?: p.applicationInfo?.loadLabel(app.packageManager)?.toString()?.removePrefix("Tachiyomi: ") ?: p.packageName,
            version = p.versionName.orEmpty(),
            code = if (Build.VERSION.SDK_INT >= 28) p.longVersionCode else p.versionCode.toLong(),
            lib = lib,
            adult = maxOf(meta.getInt("tachiyomix.contentWarning"), if (meta.getInt("tachiyomi.extension.nsfw") == 1) 2 else 0),
            keys = keys(p),
            classes = meta.getString("tachiyomi.extension.class").orEmpty().split(';').map { it.trim() }.filter { it.isNotEmpty() }.map { if (it.startsWith(".")) p.packageName + it else it },
        )
    }

    @Suppress("DEPRECATION")
    private fun keys(p: PackageInfo): List<String> {
        val s = if (Build.VERSION.SDK_INT >= 28) {
            val i = p.signingInfo
            when { i == null -> null; i.hasMultipleSigners() -> i.apkContentsSigners; else -> i.signingCertificateHistory }
        } else p.signatures
        return s.orEmpty().map { c -> MessageDigest.getInstance("SHA-256").digest(c.toByteArray()).joinToString("") { "%02x".format(it) } }
    }

    companion object {
        /** The version of Mihon's source interface that Lumen has. */
        const val LIB = "1.6"
        fun old(i: ApkInfo): String {
            val (a, b) = (i.lib.toFloatOrNull() ?: 0f) to LIB.toFloat()
            return if (a > b) "“${i.name}” is made for a newer Mihon (interface ${i.lib}; Lumen has $LIB)" else "“${i.name}” is made for an old Mihon (interface ${i.lib}; Lumen and today's Mihon use $LIB)"
        }
    }
}
