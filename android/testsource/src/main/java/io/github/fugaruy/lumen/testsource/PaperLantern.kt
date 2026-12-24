package io.github.fugaruy.lumen.testsource

import android.content.SharedPreferences
import android.text.InputType
import androidx.preference.EditTextPreference
import androidx.preference.ListPreference
import androidx.preference.PreferenceScreen
import androidx.preference.SwitchPreferenceCompat
import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.network.awaitSuccess
import eu.kanade.tachiyomi.network.interceptor.rateLimit
import eu.kanade.tachiyomi.source.ConfigurableSource
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.SourceFactory
import eu.kanade.tachiyomi.source.model.Filter
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaUpdate
import eu.kanade.tachiyomi.source.online.HttpSource
import eu.kanade.tachiyomi.util.asJsoup
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.Headers
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get

/** Two sources in one file: one in the new style, one in the old (with …Request and …Parse). */
class Lanterns : SourceFactory {
    override fun createSources(): List<Source> = listOf(PaperLantern(), OldLantern())
}

@Serializable class Entry(val slug: String, val title: String, val cover: String)
@Serializable class Listing(val items: List<Entry>, val more: Boolean)

/** The computer the test phone runs on. For a phone that's an address at home, so it has to be typed in the settings. */
private const val SITE = "http://10.0.2.2:9981"

/** The site mixes up its pictures' bytes, as some do; the source puts them right in an interceptor. */
private fun unscramble(r: Response): Response {
    if (r.header("X-Mixed") != "1") return r
    val b = r.body.bytes()
    for (i in b.indices) b[i] = (b[i].toInt() xor 0x5A).toByte()
    return r.newBuilder().body(b.toResponseBody(r.body.contentType())).build()
}

class PaperLantern : HttpSource(), ConfigurableSource {
    override val name = "Paper Lantern"
    override val lang = "en"
    override val baseUrl = SITE
    override val supportsLatest = true
    private val json: Json = Injekt.get()
    private val prefs: SharedPreferences by lazy { getSourcePreferences() }

    override val client: OkHttpClient = network.client.newBuilder().rateLimit(20).addInterceptor { unscramble(it.proceed(it.request())) }.build()
    override fun headersBuilder(): Headers.Builder = super.headersBuilder().add("Referer", "$baseUrl/")

    private suspend fun list(url: String): MangasPage {
        val l = json.decodeFromString<Listing>(client.newCall(GET(url, headers)).awaitSuccess().body.string())
        return MangasPage(l.items.map { e -> SManga.create().apply { setUrlWithoutDomain("$baseUrl/m/${e.slug}"); title = e.title; thumbnail_url = baseUrl + e.cover } }, l.more)
    }
    override suspend fun getPopularManga(page: Int) = list("$baseUrl/api/list?sort=popular&page=$page&big=${prefs.getBoolean("big", false)}")
    override suspend fun getLatestUpdates(page: Int) = list("$baseUrl/api/list?sort=latest&page=$page")
    override suspend fun getSearchManga(page: Int, query: String, filters: FilterList): MangasPage {
        if (query == "look around") return MangasPage(Nosy(client).look().map { t -> SManga.create().apply { url = "/m/x"; title = t } }, false)
        val u = "$baseUrl/api/list".toHttpUrl().newBuilder().addQueryParameter("q", query).addQueryParameter("page", "$page")
        filters.forEach { f ->
            when (f) {
                is Status -> u.addQueryParameter("status", f.values[f.state])
                is Tags -> f.state.forEach { if (it.isIncluded()) u.addQueryParameter("with", it.name) else if (it.isExcluded()) u.addQueryParameter("without", it.name) }
                is Order -> f.state?.let { u.addQueryParameter("order", "${f.values[it.index]}-${it.ascending}") }
                is Author -> if (f.state.isNotEmpty()) u.addQueryParameter("author", f.state)
                is Finished -> if (f.state) u.addQueryParameter("finished", "1")
                else -> {}
            }
        }
        return list(u.build().toString())
    }

    override suspend fun getMangaUpdate(manga: SManga, chapters: List<SChapter>, fetchDetails: Boolean, fetchChapters: Boolean): SMangaUpdate {
        val doc = client.newCall(GET(baseUrl + manga.url, headers)).awaitSuccess().asJsoup()
        val m = if (!fetchDetails) manga else SManga.create().apply {
            url = manga.url
            title = doc.selectFirst("h1")!!.text(); author = doc.selectFirst(".by")?.text(); description = doc.selectFirst(".about")?.text()
            genre = doc.select(".tag").joinToString { it.text() }; status = SManga.ONGOING; thumbnail_url = manga.thumbnail_url
            memo = buildJsonObject { put("seen", JsonPrimitive("yes")) }
        }
        val list = doc.select(".chapters a").map { a ->
            SChapter.create().apply {
                setUrlWithoutDomain(a.absUrl("href")); name = a.text(); chapter_number = a.attr("data-n").toFloat(); date_upload = a.attr("data-t").toLong() * 1000; scanlator = "Lantern Team"
                memo = buildJsonObject { put("key", JsonPrimitive(a.attr("data-key"))) }
            }
        }
        return SMangaUpdate(m, if (fetchChapters) list else chapters)
    }

    override suspend fun getPageList(chapter: SChapter): List<Page> {
        // The key only came along with the list of chapters: Lumen has to have kept it.
        val key = chapter.memo["key"]?.jsonPrimitive?.content ?: throw Exception("The chapter lost its key")
        val doc = client.newCall(GET("$baseUrl${chapter.url}?key=$key", headers)).awaitSuccess().asJsoup()
        // Pages have an address of their own; the picture's is asked for when it's needed.
        return doc.select(".page").mapIndexed { i, e -> Page(i, baseUrl + e.attr("data-url")) }
    }
    override suspend fun getImageUrl(page: Page): String = baseUrl + client.newCall(GET(page.url, headers)).awaitSuccess().body.string().trim()

    class Status : Filter.Select<String>("Status", arrayOf("Any", "Ongoing", "Completed"))
    class Tag(name: String) : Filter.TriState(name)
    class Tags : Filter.Group<Tag>("Tags", listOf("Adventure", "Comedy", "Night", "Rain").map(::Tag))
    class Order : Filter.Sort("Order", arrayOf("Title", "Date"), Selection(0, true))
    class Author : Filter.Text("Author")
    class Finished : Filter.CheckBox("Only finished")
    override fun getFilterList() = FilterList(Filter.Header("Filters work together with the search"), Status(), Author(), Finished(), Filter.Separator(), Tags(), Order())

    override fun setupPreferenceScreen(screen: PreferenceScreen) {
        SwitchPreferenceCompat(screen.context).apply { key = "big"; title = "Big covers"; summaryOn = "On"; summaryOff = "Off"; setDefaultValue(false) }.let(screen::addPreference)
        ListPreference(screen.context).apply { key = "quality"; title = "Picture quality"; entries = arrayOf("Normal", "High"); entryValues = arrayOf("n", "h"); setDefaultValue("n"); summary = "%s" }.let(screen::addPreference)
        EditTextPreference(screen.context).apply { key = "address"; title = "Address"; setDefaultValue(SITE); summary = SITE }.let(screen::addPreference)
        EditTextPreference(screen.context).apply {
            key = "pass"; title = "Library card"; dialogTitle = title
            setOnBindEditTextListener { it.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD }
            summary = prefs.getString("pass", "")!!.ifEmpty { "Not set" }
            setOnPreferenceChangeListener { _, v -> (v as String).length >= 4 }
        }.let(screen::addPreference)
    }
}

/** A site that wants to see a person first. */
class OldLantern : HttpSource() {
    override val name = "Old Lantern"
    override val lang = "ja"
    override val baseUrl = "$SITE/old"
    override val supportsLatest = false
    override fun popularMangaRequest(page: Int): Request = GET("$baseUrl/list?page=$page", headers)
    override fun popularMangaParse(response: Response): MangasPage = MangasPage(response.asJsoup().select("a.m").map { a ->
        SManga.create().apply { setUrlWithoutDomain(a.absUrl("href")); title = a.text(); thumbnail_url = a.attr("data-cover") }
    }, false)
    override fun searchMangaRequest(page: Int, query: String, filters: FilterList): Request = GET("$baseUrl/list?q=$query", headers)
    override fun searchMangaParse(response: Response) = popularMangaParse(response)
    override fun mangaDetailsRequest(manga: SManga): Request = GET(SITE + manga.url, headers)
    override fun mangaDetailsParse(response: Response): SManga = SManga.create().apply { title = response.asJsoup().selectFirst("h1")!!.text(); status = SManga.COMPLETED }
    override fun chapterListRequest(manga: SManga): Request = GET(SITE + manga.url, headers)
    override fun chapterListParse(response: Response): List<SChapter> = response.asJsoup().select(".chapters a").map { a -> SChapter.create().apply { setUrlWithoutDomain(a.absUrl("href")); name = a.text() } }
    override fun pageListRequest(chapter: SChapter): Request = GET(SITE + chapter.url, headers)
    override fun pageListParse(response: Response): List<Page> = response.asJsoup().select("img.p").mapIndexed { i, e -> Page(i, "", e.absUrl("src")) }
}
