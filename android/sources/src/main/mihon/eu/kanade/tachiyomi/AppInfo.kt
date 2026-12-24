package eu.kanade.tachiyomi

import eu.kanade.tachiyomi.source.model.SManga

/** Used by extensions. (Lumen's own version.) */
@Suppress("UNUSED")
object AppInfo {
    fun getVersionCode(): Int = 20
    fun getVersionName(): String = "0.20.0"
    fun getSupportedImageMimeTypes(): List<String> = listOf("image/jpeg", "image/png", "image/webp", "image/gif", "image/avif")
    fun getMaxContentRating(): SManga.ContentRating = SManga.ContentRating.Adults
}
