package io.github.fugaruy.lumen.sources

import android.annotation.SuppressLint
import android.app.Application
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.InputType
import android.widget.EditText
import androidx.preference.CheckBoxPreference
import androidx.preference.EditTextPreference
import androidx.preference.ListPreference
import androidx.preference.MultiSelectListPreference
import androidx.preference.Preference
import androidx.preference.PreferenceGroup
import androidx.preference.PreferenceManager
import androidx.preference.PreferenceScreen
import androidx.preference.TwoStatePreference
import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.network.HttpException
import eu.kanade.tachiyomi.network.JavaScriptEngine
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.network.awaitSuccess
import eu.kanade.tachiyomi.source.ConfigurableSource
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.SourceFactory
import eu.kanade.tachiyomi.source.model.Filter
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.online.HttpSource
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.protobuf.ProtoBuf
import nl.adaptivity.xmlutil.XmlDeclMode
import nl.adaptivity.xmlutil.core.XmlVersion
import nl.adaptivity.xmlutil.serialization.XML
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Response
import org.json.JSONArray
import org.json.JSONObject
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.InjektScope
import uy.kohesive.injekt.api.addSingleton
import uy.kohesive.injekt.api.addSingletonFactory
import uy.kohesive.injekt.registry.default.DefaultRegistrar
import java.net.ConnectException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.SSLException

/** Answers questions with the sources of one file. Runs in that file's closed box (BoxService). */
class Host(context: Context, what: JSONObject, apk: ByteArray) {
    private val app: Application = Outside.App(context.applicationContext)
    private val network = NetworkHelper(app)
    private val sources: List<Source>

    init {
        // What Mihon hands to its sources (they ask for these by type).
        Injekt = InjektScope(DefaultRegistrar())
        Injekt.addSingleton<Application>(app)
        Injekt.addSingleton<Context>(app)
        Injekt.addSingleton(network)
        Injekt.addSingletonFactory { JavaScriptEngine(app) }
        Injekt.addSingletonFactory { Json { ignoreUnknownKeys = true; explicitNulls = false } }
        Injekt.addSingletonFactory<ProtoBuf> { ProtoBuf }
        Injekt.addSingletonFactory {
            XML.v1 {
                policy { ignoreUnknownChildren(); autoPolymorphic = true }
                xmlDeclMode = XmlDeclMode.Charset
                xmlVersion = XmlVersion.XML10
                setIndent(2)
            }
        }
        val names = what.getJSONArray("classes").let { a -> (0 until a.length()).map { a.getString(it) } }
        val loader = SourceLoader.load(apk, app.classLoader)
        sources = names.flatMap { name ->
            when (val o = Class.forName(name, false, loader).getDeclaredConstructor().newInstance()) {
                is Source -> listOf(o)
                is SourceFactory -> o.createSources()
                else -> throw Refused("Lumen doesn't know this kind of source")
            }
        }
        if (sources.isEmpty()) throw Refused("There are no sources in this file")
    }

    suspend fun answer(q: JSONObject): Answer = when (val op = q.getString("op")) {
        "sources" -> Answer(JSONObject().put("sources", JSONArray(sources.map(::source))))
        "browse" -> Answer(browse(find(q), q))
        "filters" -> Answer(JSONObject().put("filters", filters(find(q).getFilterList())))
        "manga" -> Answer(manga(find(q), q))
        "pages" -> Answer(pages(find(q), q))
        "image" -> image(find(q), q)
        "prefs" -> Answer(JSONObject().put("prefs", onMain { Settings(find(q)).list() }))
        "pref" -> Answer(onMain { Settings(find(q)).set(q.getString("key"), q.opt("value")) })
        "address" -> Answer(address(find(q), q))
        // (its own cookies; the gate forgets what the site's page gave)
        "forget" -> { q.getString("url").toHttpUrlOrNull()?.let { Outside.cookies.remove(it, null) }; Answer(JSONObject()) }
        else -> throw Refused("Unknown question: $op")
    }

    private fun find(q: JSONObject): Source {
        val id = q.getString("id")
        return sources.firstOrNull { it.id.toString() == id } ?: throw Refused("This source isn't in its file any more. It may have a new name after an update")
    }

    @Suppress("DEPRECATION")
    private fun source(s: Source): JSONObject = JSONObject().put("id", s.id.toString()).put("name", s.name).put("lang", s.lang.ifEmpty { s.language })
        .put("base", quiet { (s as? HttpSource)?.baseUrl }.orEmpty()).put("home", quiet { (s as? HttpSource)?.getHomeUrl() }.orEmpty())
        .put("latest", quiet { s.supportsLatest } == true).put("settings", s is ConfigurableSource)

    // ---------------------------------------------------------------- lists

    private suspend fun browse(s: Source, q: JSONObject): JSONObject {
        val page = q.optInt("page", 1).coerceAtLeast(1)
        val r: MangasPage = when (q.optString("mode")) {
            "latest" -> s.getLatestUpdates(page)
            "search" -> s.getSearchManga(page, q.optString("q"), s.getFilterList().also { fill(it, q.optJSONArray("filters")) })
            else -> s.getPopularManga(page)
        }
        return JSONObject().put("next", r.hasNextPage).put("items", JSONArray(r.mangas.map { m ->
            JSONObject().put("url", m.url).put("title", m.title).put("cover", m.thumbnail_url.orEmpty()).put("memo", memo(m.memo))
        }))
    }

    // Filters go to Lumen as a list, and come back as the same list with the choices in it.
    private fun filters(l: List<*>): JSONArray = JSONArray(l.filterIsInstance<Filter<*>>().map { f ->
        val o = JSONObject().put("name", f.name)
        when (f) {
            is Filter.Header -> o.put("type", "header")
            is Filter.Separator -> o.put("type", "line")
            is Filter.Select<*> -> o.put("type", "select").put("options", JSONArray(f.values.map { it.toString() })).put("state", f.state)
            is Filter.Text -> o.put("type", "text").put("state", f.state)
            is Filter.CheckBox -> o.put("type", "check").put("state", f.state)
            is Filter.TriState -> o.put("type", "tri").put("state", f.state)
            is Filter.Sort -> o.put("type", "sort").put("options", JSONArray(f.values.toList())).put("state", f.state?.index ?: -1).put("up", f.state?.ascending ?: false)
            is Filter.Group<*> -> o.put("type", "group").put("items", filters(f.state))
        }
        o
    })

    private fun fill(l: List<*>, v: JSONArray?) {
        if (v == null) return
        l.filterIsInstance<Filter<*>>().forEachIndexed { i, f ->
            val o = v.optJSONObject(i) ?: return@forEachIndexed
            if (o.optString("name") != f.name) return@forEachIndexed
            when (f) {
                is Filter.Select<*> -> f.state = o.optInt("state", f.state).coerceIn(0, maxOf(0, f.values.size - 1))
                is Filter.Text -> f.state = o.optString("state", f.state)
                is Filter.CheckBox -> f.state = o.optBoolean("state", f.state)
                is Filter.TriState -> f.state = o.optInt("state", f.state).coerceIn(0, 2)
                is Filter.Sort -> f.state = o.optInt("state", -1).takeIf { it in f.values.indices }?.let { Filter.Sort.Selection(it, o.optBoolean("up")) }
                is Filter.Group<*> -> fill(f.state, o.optJSONArray("items"))
                else -> {}
            }
        }
    }

    // ---------------------------------------------------------------- one manga

    private fun memo(m: kotlinx.serialization.json.JsonObject): String = if (m.isEmpty()) "" else m.toString()
    private fun memo(s: String) = quiet { Json.parseToJsonElement(s).jsonObject }

    @Suppress("DEPRECATION")
    private fun manga(q: JSONObject): SManga = SManga.create().apply {
        url = q.getString("url"); title = q.optString("title"); thumbnail_url = q.optString("cover").ifEmpty { null }
        author = q.optString("author").ifEmpty { null }; artist = q.optString("artist").ifEmpty { null }; description = q.optString("about").ifEmpty { null }
        genre = q.optString("genres").ifEmpty { null }
        memo(q.optString("memo"))?.let { memo = it }
        initialized = q.optBoolean("known")
    }

    @Suppress("DEPRECATION")
    private fun chapter(q: JSONObject): SChapter = SChapter.create().apply {
        url = q.getString("url"); name = q.optString("name"); date_upload = q.optLong("date") * 1000; scanlator = q.optString("scanlator").ifEmpty { null }
        chapter_number = q.optDouble("number", -1.0).toFloat()
        memo(q.optString("memo"))?.let { memo = it }
    }

    @Suppress("DEPRECATION")
    private suspend fun manga(s: Source, q: JSONObject): JSONObject {
        val m = manga(q)
        val have = q.optJSONArray("chapters")?.let { a -> (0 until a.length()).map { chapter(a.getJSONObject(it)) } }.orEmpty()
        val (details, chapters) = q.optBoolean("details") to q.optBoolean("list")
        val u = s.getMangaUpdate(m, have, details, chapters)
        val out = JSONObject()
        if (details) {
            val d = u.manga()
            val title = quiet { d.title }.orEmpty().ifEmpty { m.title }
            out.put("manga", JSONObject().put("title", title).put("author", d.author.orEmpty()).put("artist", d.artist.orEmpty()).put("about", d.description.orEmpty())
                .put("genres", JSONArray(d.genres)).put("status", d.status).put("cover", d.thumbnail_url ?: m.thumbnail_url.orEmpty()).put("memo", memo(d.memo))
                .put("reading", when (d.readingMode) { SManga.ReadingMode.RightToLeft -> "rtl"; SManga.ReadingMode.LeftToRight -> "ltr"; SManga.ReadingMode.LongStrip -> "webtoon"; null -> "" })
                .put("url", quiet { d.url } ?: m.url))
        }
        if (chapters) {
            // Sources list the newest first; Lumen keeps them in reading order.
            out.put("chapters", JSONArray(u.chapters().asReversed().map { c ->
                (s as? HttpSource)?.let { quiet { it.prepareNewChapter(c, m) } }
                JSONObject().put("url", c.url).put("name", c.name).put("number", c.chapter_number.toDouble().let { if (it.isFinite() && it >= 0) it else -1.0 })
                    .put("date", c.date_upload / 1000).put("scanlator", c.scanlator.orEmpty()).put("memo", memo(c.memo))
                    .put("locked", c.contentAccess is SChapter.ContentAccess.Locked || c.contentAccess is SChapter.ContentAccess.Scheduled)
            }))
        }
        return out
    }

    // ---------------------------------------------------------------- pages and pictures

    private suspend fun pages(s: Source, q: JSONObject): JSONObject = JSONObject().put("pages", JSONArray(s.getPageList(chapter(q)).map { p ->
        JSONObject().put("url", p.url).put("image", p.imageUrl.orEmpty())
    }))

    /** A page of a chapter, or a cover, asked for the way the source does it (headers, cookies, unscrambling). */
    private suspend fun image(s: Source, q: JSONObject): Answer {
        val http = s as? HttpSource ?: throw Refused("This source has no pictures of its own")
        val cover = q.optString("cover")
        val r: Response = if (cover.isNotEmpty()) http.client.newCall(GET(cover, http.headers)).awaitSuccess() else {
            val page = Page(q.optInt("index"), q.optString("url"), q.optString("image").ifEmpty { null })
            if (page.imageUrl.isNullOrEmpty()) page.imageUrl = http.getImageUrl(page)
            http.getImage(page)
        }
        return r.use {
            val type = it.header("Content-Type").orEmpty()
            val b = it.body.bytes()
            if (b.isEmpty()) throw Refused("The site sent an empty picture")
            Answer(JSONObject().put("type", type), b)
        }
    }

    private fun address(s: Source, q: JSONObject): JSONObject {
        val http = s as? HttpSource
        val url = quiet { q.optJSONObject("chapter")?.let { http?.getChapterUrl(chapter(it)) } } ?: quiet { q.optJSONObject("manga")?.let { http?.getMangaUrl(manga(it)) } }
            ?: quiet { http?.getHomeUrl() }
        return JSONObject().put("url", url.orEmpty())
    }

    // ---------------------------------------------------------------- a source's own settings

    /** The settings screen a source fills in: Android's own objects stay the model, Lumen draws them in its own way. */
    @SuppressLint("RestrictedApi")
    private inner class Settings(s: Source) {
        private val screen: PreferenceScreen

        init {
            val source = s as? ConfigurableSource ?: throw Refused("This source has no settings")
            val m = PreferenceManager(app)
            m.sharedPreferencesName = "source_${s.id}"
            screen = m.createPreferenceScreen(app)
            source.setupPreferenceScreen(screen)
            m.setPreferences(screen)
        }

        private fun walk(g: PreferenceGroup): List<Preference> = (0 until g.preferenceCount).map { g.getPreference(it) }.filter { it.isVisible }
            .flatMap { if (it is PreferenceGroup) listOf(it) + walk(it) else listOf(it) }

        /** Passwords are never sent on: only whether there is one. */
        private fun secret(p: EditTextPreference): Boolean {
            val words = "${p.key} ${p.title}".lowercase()
            if (listOf("password", "passwd", "passphrase", "api key", "apikey", "api_key", "token", "secret").any { it in words }) return true
            // (what the source does to the field is only readable inside that library)
            return try {
                val field = EditText(app)
                val get = EditTextPreference::class.java.getDeclaredMethod("getOnBindEditTextListener").apply { isAccessible = true }
                quiet { (get.invoke(p) as? EditTextPreference.OnBindEditTextListener)?.onBindEditText(field) }
                val v = field.inputType and InputType.TYPE_MASK_VARIATION
                field.inputType and InputType.TYPE_MASK_CLASS == InputType.TYPE_CLASS_TEXT && (v == InputType.TYPE_TEXT_VARIATION_PASSWORD || v == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD) ||
                    field.transformationMethod is android.text.method.PasswordTransformationMethod
            } catch (t: Throwable) {
                // Can't tell: then it's treated like one.
                android.util.Log.w("Lumen", "box: a text field", t)
                true
            }
        }

        fun list(): JSONArray = JSONArray(walk(screen).mapIndexed { i, p ->
            val o = JSONObject().put("key", p.key ?: "#$i").put("title", p.title?.toString().orEmpty()).put("sub", p.summary?.toString().orEmpty()).put("on", p.isEnabled)
            when (p) {
                is PreferenceGroup -> o.put("type", "header")
                is MultiSelectListPreference -> o.put("type", "many").put("options", JSONArray(p.entries.orEmpty().map { it.toString() })).put("values", JSONArray(p.entryValues.orEmpty().map { it.toString() })).put("value", JSONArray(p.values.toList()))
                is ListPreference -> o.put("type", "one").put("options", JSONArray(p.entries.orEmpty().map { it.toString() })).put("values", JSONArray(p.entryValues.orEmpty().map { it.toString() })).put("value", p.value.orEmpty())
                is EditTextPreference -> {
                    val v = p.text.orEmpty()
                    val hide = secret(p)
                    if (hide && v.isNotEmpty() && v in o.getString("sub")) o.put("sub", "Saved")
                    o.put("type", if (hide) "secret" else "text").put("value", if (hide) "" else v).put("has", v.isNotEmpty())
                }
                is TwoStatePreference -> {
                    val words = if (p.isChecked) p.summaryOn else p.summaryOff
                    if (!words.isNullOrEmpty()) o.put("sub", words.toString())
                    o.put("type", if (p is CheckBoxPreference) "check" else "switch").put("value", p.isChecked)
                }
                else -> o.put("type", if (p.onPreferenceClickListener != null) "button" else "note")
            }
            o
        })

        fun set(key: String, value: Any?): JSONObject {
            val p = walk(screen).filterIndexed { i, x -> (x.key ?: "#$i") == key }.firstOrNull() ?: throw Refused("That setting isn't there any more")
            // (Sources like to show "restart the app" on the screen at this point. A box has no screen: that's not a no.)
            fun ok(v: Any) { val yes = try { p.callChangeListener(v) } catch (t: Throwable) { if (t.stackTrace.any { it.className.startsWith("android.widget.Toast") }) true else throw t }; if (!yes) throw Refused("The source didn't accept that") }
            when (p) {
                is MultiSelectListPreference -> { val a = value as JSONArray; val v = (0 until a.length()).map { a.getString(it) }.toMutableSet(); ok(v); p.values = v }
                is ListPreference -> { val v = value.toString(); ok(v); p.value = v }
                is EditTextPreference -> { val v = value.toString(); ok(v); p.text = v }
                is TwoStatePreference -> { val v = value == true; ok(v); p.isChecked = v }
                else -> p.onPreferenceClickListener?.onPreferenceClick(p)
            }
            return JSONObject().put("prefs", list())
        }
    }

    private fun <T> onMain(f: () -> T): T {
        if (Looper.myLooper() == Looper.getMainLooper()) return f()
        val out = AtomicReference<Result<T>>()
        val done = CountDownLatch(1)
        Handler(Looper.getMainLooper()).post { out.set(runCatching(f)); done.countDown() }
        done.await()
        return out.get().getOrThrow()
    }

    companion object {
        inline fun <T> quiet(f: () -> T?): T? = try { f() } catch (_: Exception) { null } catch (_: LinkageError) { null }

        /** When a source last tried to open a web browser of its own. */
        @Volatile private var browser = -100_000L
        private fun wantsBrowser(t: Throwable) = generateSequence(t) { it.cause }.take(12).any { x -> x.stackTrace.any { it.className.startsWith("android.webkit.") || it.className.startsWith("com.android.webview.") } }
        /** Something went wrong outside of a question (on the main thread). */
        fun noticed(t: Throwable) { if (wantsBrowser(t)) browser = SystemClock.elapsedRealtime() }

        /** Says in plain words what went wrong. */
        fun problem(t: Throwable): JSONObject {
            val chain = generateSequence(t) { it.cause }.take(12).toList()
            val o = JSONObject()
            chain.firstNotNullOfOrNull { it as? CheckNeeded }?.let { return o.put("error", it.message).put("check", it.url) }
            chain.firstNotNullOfOrNull { it as? Refused }?.let { return o.put("error", it.message) }
            chain.firstNotNullOfOrNull { it as? Outside.AtHome }?.let { return o.put("error", it.message) }
            noticed(t)
            if (SystemClock.elapsedRealtime() - browser < 45_000) return o.put("error", "This source needs a web browser of its own, and the closed box it runs in has none. It can't work in Lumen for now").put("kind", "browser")
            if (chain.any { it is SecurityException && it.message.orEmpty().contains("INTERNET") }) return o.put("error", "This source goes to the internet in a way its closed box doesn't allow").put("kind", "internet")
            val last = chain.last()
            val http = chain.firstNotNullOfOrNull { it as? HttpException }
            val text = when {
                http != null -> when (http.code) {
                    401 -> "The site wants you to sign in (error 401)"
                    403 -> "The site refused (error 403)"
                    404 -> "The site doesn't have this page any more (error 404)"
                    429 -> "The site says: too many requests. Wait a minute and try again (error 429)"
                    in 500..599 -> "The site has a problem of its own right now (error ${http.code})"
                    else -> "The site answered with error ${http.code}"
                }
                chain.any { it is UnknownHostException } -> "Couldn't find the site. Its address may have changed, or there's no internet"
                chain.any { it is SocketTimeoutException } -> "The site took too long to answer"
                chain.any { it is ConnectException } -> "Couldn't connect to the site"
                chain.any { it is SSLException } -> "The site's secure connection failed"
                last is LinkageError -> "This source needs something Lumen doesn't have (${last.message?.take(160)})"
                last is UnsupportedOperationException && last.message == null -> "This source can't do that"
                else -> last.message?.trim()?.takeIf { it.isNotEmpty() }?.take(300) ?: last.javaClass.simpleName
            }
            return o.put("error", text).put("kind", last.javaClass.name)
        }
    }
}
