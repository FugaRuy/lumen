# The build makes Limusic smaller and faster, as Limusic's own build does, with its own rules (../limusic/androidApp/proguard-rules.pro,
# named in build.gradle). What is below stays exactly as it is.

# Lumen's own: its Rust side calls this by name.
-keep class io.github.fugaruy.** { *; }

# Limusic and Aeri: Parts.java starts them by their names.
-keep class com.simohypers.limusic.LimusicApplication { *; }
-keep class io.github.grapedjuice.ytmrs.YtmApp { *; }

# What Mihon's sources use without bringing it along (the same list as in sources/build.gradle; Mihon keeps these too).
-keep class eu.kanade.** { *; }
-keep class tachiyomi.** { *; }
-keep class mihon.** { *; }
-keep class keiyoushi.** { *; }
-keep class androidx.preference.** { *; }
-keep class kotlin.** { *; }
-keep class kotlinx.** { *; }
-keep class okhttp3.** { *; }
-keep class okio.** { *; }
-keep class org.jsoup.** { *; }
-keep class rx.** { *; }
-keep class uy.kohesive.injekt.** { *; }
-keep class app.cash.quickjs.** { *; }
-keep class nl.adaptivity.** { *; }
-keep class com.squareup.zstd.** { *; }
-keep class org.brotli.** { *; }

# Names stay readable: when something breaks, the message says where.
-dontobfuscate
-keepattributes *
-dontwarn sun.misc.**
-dontwarn org.jspecify.annotations.**
-dontwarn com.google.re2j.**
