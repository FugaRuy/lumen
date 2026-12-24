package eu.kanade.tachiyomi.util

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Build
import java.io.IOException
import java.io.InputStream
import java.nio.ByteBuffer
import android.graphics.ImageDecoder as AndroidDecoder

/** (Lumen's own version, with Android's decoder.) */
@Suppress("UNUSED")
object ImageDecoder {
    fun decode(stream: InputStream): Bitmap {
        val bytes = stream.readBytes()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            return AndroidDecoder.decodeBitmap(AndroidDecoder.createSource(ByteBuffer.wrap(bytes))) { d, _, _ -> d.allocator = AndroidDecoder.ALLOCATOR_SOFTWARE }
        }
        return BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: throw IOException("This picture can't be decoded")
    }
}
